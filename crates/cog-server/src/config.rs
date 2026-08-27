//! Server-owned settings from the nearest `.cog.config`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use cog_core::{MAX_MAIL_ENTRY_BYTES, MAX_PROVIDER_BATCH_BYTES};

/// Embedded broker and provider-driver settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMailConfig {
    pub entry_max_bytes: usize,
    pub batch_max_bytes: usize,
    pub coalesce_ms: u64,
    pub max_delay_ms: u64,
    pub presence_lease_ms: u64,
    pub presence_renew_ms: u64,
    pub retry_base_ms: u64,
    pub retry_max_ms: u64,
    pub completion_timeout_ms: u64,
    pub offline_retire_ms: Option<u64>,
    pub codex_command: Vec<String>,
    pub codex_endpoint: Option<String>,
    pub claude_command: Vec<String>,
}

impl Default for AgentMailConfig {
    fn default() -> Self {
        Self {
            entry_max_bytes: MAX_MAIL_ENTRY_BYTES,
            batch_max_bytes: MAX_PROVIDER_BATCH_BYTES,
            coalesce_ms: 30_000,
            max_delay_ms: 60_000,
            presence_lease_ms: 60_000,
            presence_renew_ms: 20_000,
            retry_base_ms: 1_000,
            retry_max_ms: 60_000,
            completion_timeout_ms: 1_800_000,
            offline_retire_ms: None,
            codex_command: vec!["codex".into(), "app-server".into()],
            codex_endpoint: None,
            claude_command: vec!["claude".into()],
        }
    }
}

/// Configuration consumed by `cogd` at startup.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// `None` means unrestricted; `Some(empty)` intentionally denies all note
    /// topics.
    pub valid_note_topics: Option<BTreeSet<String>>,
    pub agent_mail: AgentMailConfig,
}

/// Walk upward from `start` and return the nearest `.cog.config`, if present.
pub fn find_config(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(current) = dir {
        let candidate = current.join(".cog.config");
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = current.parent();
    }
    None
}

/// Load the nearest `.cog.config`, or unrestricted defaults when none exists.
pub fn load_config(start: &Path) -> Result<ServerConfig> {
    match find_config(start) {
        Some(path) => {
            let text =
                fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            parse_config(&text).with_context(|| format!("parsing {}", path.display()))
        }
        None => Ok(ServerConfig::default()),
    }
}

/// Parse the optional `notes { valid-topics "…" }` server setting. Other
/// blocks, including the client-owned `client` block, are ignored.
pub fn parse_config(text: &str) -> Result<ServerConfig> {
    let document =
        kdl::KdlDocument::parse(text).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let mut config = ServerConfig::default();
    if let Some(notes) = document.get("notes") {
        let Some(children) = notes.children() else {
            bail!("notes must contain a valid-topics setting");
        };
        let Some(setting) = children.get("valid-topics") else {
            bail!("notes must contain a valid-topics setting");
        };

        let mut topics = BTreeSet::new();
        for entry in setting.entries() {
            if entry.name().is_some() {
                bail!("notes.valid-topics accepts only positional string values");
            }
            let Some(topic) = entry.value().as_string() else {
                bail!("notes.valid-topics values must be strings");
            };
            cog_core::validate_topic(topic)
                .map_err(|error| anyhow::anyhow!("invalid notes.valid-topics value: {error}"))?;
            if !topics.insert(topic.to_owned()) {
                bail!("duplicate notes.valid-topics value {topic:?}");
            }
        }
        config.valid_note_topics = Some(topics);
    }

    if let Some(mail) = document.get("agent-mail") {
        let children = mail
            .children()
            .ok_or_else(|| anyhow::anyhow!("agent-mail must contain settings"))?;
        let settings = &mut config.agent_mail;
        set_usize(children, "entry-max-bytes", &mut settings.entry_max_bytes)?;
        set_usize(children, "batch-max-bytes", &mut settings.batch_max_bytes)?;
        set_u64(children, "coalesce-ms", &mut settings.coalesce_ms)?;
        set_u64(children, "max-delay-ms", &mut settings.max_delay_ms)?;
        set_u64(
            children,
            "presence-lease-ms",
            &mut settings.presence_lease_ms,
        )?;
        set_u64(
            children,
            "presence-renew-ms",
            &mut settings.presence_renew_ms,
        )?;
        set_u64(children, "retry-base-ms", &mut settings.retry_base_ms)?;
        set_u64(children, "retry-max-ms", &mut settings.retry_max_ms)?;
        set_u64(
            children,
            "completion-timeout-ms",
            &mut settings.completion_timeout_ms,
        )?;
        if let Some(node) = children.get("offline-retire-ms") {
            settings.offline_retire_ms = Some(single_positive_integer(node, "offline-retire-ms")?);
        }
        if let Some(node) = children.get("codex-command") {
            settings.codex_command = command(node, "codex-command")?;
        }
        if let Some(node) = children.get("claude-command") {
            settings.claude_command = command(node, "claude-command")?;
        }
        if let Some(node) = children.get("codex-endpoint") {
            settings.codex_endpoint = Some(single_string(node, "codex-endpoint")?);
        }
        if settings
            .codex_endpoint
            .as_deref()
            .is_some_and(|endpoint| endpoint != "stdio://")
        {
            bail!("agent-mail codex-endpoint currently supports only stdio://");
        }
        if settings.presence_renew_ms >= settings.presence_lease_ms {
            bail!("agent-mail presence-renew-ms must be less than presence-lease-ms");
        }
        if settings.entry_max_bytes > settings.batch_max_bytes {
            bail!("agent-mail entry-max-bytes must not exceed batch-max-bytes");
        }
        if settings.retry_base_ms > settings.retry_max_ms {
            bail!("agent-mail retry-base-ms must not exceed retry-max-ms");
        }
        if settings.coalesce_ms > settings.max_delay_ms {
            bail!("agent-mail coalesce-ms must not exceed max-delay-ms");
        }
    }

    Ok(config)
}

fn set_usize(document: &kdl::KdlDocument, name: &str, target: &mut usize) -> Result<()> {
    if let Some(node) = document.get(name) {
        *target = usize::try_from(single_positive_integer(node, name)?)
            .map_err(|_| anyhow::anyhow!("agent-mail {name} is too large"))?;
    }
    Ok(())
}

fn set_u64(document: &kdl::KdlDocument, name: &str, target: &mut u64) -> Result<()> {
    if let Some(node) = document.get(name) {
        *target = single_positive_integer(node, name)?;
    }
    Ok(())
}

fn single_positive_integer(node: &kdl::KdlNode, name: &str) -> Result<u64> {
    if node.entries().len() != 1 || node.entries()[0].name().is_some() {
        bail!("agent-mail {name} requires one positional integer");
    }
    let value = node.entries()[0]
        .value()
        .as_integer()
        .ok_or_else(|| anyhow::anyhow!("agent-mail {name} must be an integer"))?;
    u64::try_from(value)
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| anyhow::anyhow!("agent-mail {name} must be positive"))
}

fn single_string(node: &kdl::KdlNode, name: &str) -> Result<String> {
    if node.entries().len() != 1 || node.entries()[0].name().is_some() {
        bail!("agent-mail {name} requires one positional string");
    }
    node.entries()[0]
        .value()
        .as_string()
        .map(str::to_owned)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("agent-mail {name} must be a non-empty string"))
}

fn command(node: &kdl::KdlNode, name: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for entry in node.entries() {
        if entry.name().is_some() {
            bail!("agent-mail {name} accepts only positional strings");
        }
        let value = entry
            .value()
            .as_string()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| anyhow::anyhow!("agent-mail {name} values must be non-empty strings"))?;
        out.push(value.to_owned());
    }
    if out.is_empty() {
        bail!("agent-mail {name} requires at least one command element");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topics(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn missing_notes_block_is_unrestricted() {
        let config = parse_config("client { url \"http://localhost:1\" }").unwrap();
        assert_eq!(config.valid_note_topics, None);
    }

    #[test]
    fn parses_valid_topics_alongside_client_config() {
        let config = parse_config(
            "client { actor \"agent\" }\nnotes { valid-topics \"decision\" \"progress\" }",
        )
        .unwrap();
        assert_eq!(
            config.valid_note_topics,
            Some(topics(&["decision", "progress"]))
        );
    }

    #[test]
    fn empty_valid_topics_setting_denies_every_topic() {
        let config = parse_config("notes { valid-topics }").unwrap();
        assert_eq!(config.valid_note_topics, Some(BTreeSet::new()));
    }

    #[test]
    fn rejects_duplicate_invalid_and_non_string_topics() {
        assert!(parse_config("notes { valid-topics \"decision\" \"decision\" }").is_err());
        assert!(parse_config("notes { valid-topics \"\" }").is_err());
        assert!(parse_config("notes { valid-topics 7 }").is_err());
    }

    #[test]
    fn repository_config_contains_the_canonical_topics() {
        let config = parse_config(include_str!("../../../.cog.config")).unwrap();
        assert_eq!(
            config.valid_note_topics,
            Some(topics(&[
                "authorization",
                "blocker",
                "decision",
                "deployment",
                "deviation",
                "finding",
                "progress",
                "review",
                "verification",
            ]))
        );
    }

    #[test]
    fn discovery_walks_up_and_absence_uses_defaults() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("a/b");
        fs::create_dir_all(&nested).unwrap();
        assert_eq!(load_config(&nested).unwrap(), ServerConfig::default());

        let path = root.path().join(".cog.config");
        fs::write(&path, "notes { valid-topics \"decision\" }").unwrap();
        assert_eq!(find_config(&nested), Some(path));
        assert_eq!(
            load_config(&nested).unwrap().valid_note_topics,
            Some(topics(&["decision"]))
        );
    }

    #[test]
    fn parses_and_validates_agent_mail_configuration() {
        let config = parse_config(
            "agent-mail {
                entry-max-bytes 1024
                batch-max-bytes 4096
                coalesce-ms 30000
                max-delay-ms 60000
                presence-lease-ms 90000
                presence-renew-ms 30000
                retry-base-ms 250
                retry-max-ms 8000
                completion-timeout-ms 1200000
                offline-retire-ms 3600000
                codex-command \"custom-codex\" \"app-server\"
                codex-endpoint \"stdio://\"
                claude-command \"custom-claude\"
            }",
        )
        .unwrap();
        assert_eq!(config.agent_mail.entry_max_bytes, 1024);
        assert_eq!(config.agent_mail.batch_max_bytes, 4096);
        assert_eq!(config.agent_mail.coalesce_ms, 30_000);
        assert_eq!(config.agent_mail.max_delay_ms, 60_000);
        assert_eq!(config.agent_mail.presence_lease_ms, 90_000);
        assert_eq!(config.agent_mail.presence_renew_ms, 30_000);
        assert_eq!(config.agent_mail.completion_timeout_ms, 1_200_000);
        assert_eq!(config.agent_mail.offline_retire_ms, Some(3_600_000));
        assert_eq!(config.agent_mail.codex_command[0], "custom-codex");
        assert_eq!(
            config.agent_mail.codex_endpoint.as_deref(),
            Some("stdio://")
        );
        assert_eq!(config.agent_mail.claude_command, vec!["custom-claude"]);

        assert!(parse_config("agent-mail { presence-lease-ms 10 presence-renew-ms 20 }").is_err());
        assert!(parse_config("agent-mail { entry-max-bytes 10 batch-max-bytes 5 }").is_err());
        assert!(parse_config("agent-mail { codex-command }").is_err());
        assert!(parse_config("agent-mail { coalesce-ms 20 max-delay-ms 10 }").is_err());
    }
}
