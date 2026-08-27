//! Content-addressed ids.
//!
//! An id is SHA-256 over canonical parts joined by `|`, base36-encoded and
//! truncated to an adaptive length. Per spec-graph, the id is fixed at creation
//! and never recomputed when content changes. This module is the pure derivation;
//! the adaptive-length choice and the uniqueness/nonce loop are driven by
//! `cog-store`, which alone can count existing ids and check uniqueness.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const BASE36: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// Minimum adaptive id length, in base36 characters.
pub const MIN_LEN: usize = 3;
/// Maximum adaptive id length, in base36 characters.
pub const MAX_LEN: usize = 8;
/// Collision-probability ceiling used to pick the adaptive length.
pub const MAX_COLLISION_PROB: f64 = 0.25;

// `derive` reads 8 bytes (64 bits) of the digest into `acc`. If `36^MAX_LEN`
// exceeded 2^64, `acc % modulus` would leave the high base36 chars permanently
// zero — capped entropy with no error. 36^12 < 2^64 < 36^13, so guard MAX_LEN.
const _: () = assert!(
    MAX_LEN <= 12,
    "36^MAX_LEN must fit in the 64 bits derive() reads"
);

/// A content-addressed identifier for a graph or node.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HashId(String);

impl HashId {
    /// Wrap an existing id string (e.g. one read back from storage).
    pub fn from_stored(s: impl Into<String>) -> Self {
        HashId(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Derive an id from canonical `parts` joined by `|`, hashed and base36-encoded
    /// to `length` characters. Deterministic in its inputs.
    pub fn derive(parts: &[&str], length: usize) -> Self {
        let joined = parts.join("|");
        let digest = Sha256::digest(joined.as_bytes());
        let mut acc: u128 = 0;
        for &b in digest.iter().take(8) {
            acc = (acc << 8) | b as u128;
        }
        HashId(base36(acc, length))
    }
}

impl std::fmt::Display for HashId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Node id over `content | creator | created_ns | nonce`. `content` stands in for
/// beads' title/description because cog content is opaque JSON. The leading
/// `"node"` tag domain-separates node ids from graph ids so the two kinds cannot
/// collide on matching surface strings.
pub fn node_id(content: &str, creator: &str, created_ns: i64, nonce: u64, length: usize) -> HashId {
    HashId::derive(
        &[
            "node",
            content,
            creator,
            &created_ns.to_string(),
            &nonce.to_string(),
        ],
        length,
    )
}

/// Graph id over its creation metadata, not its node set. The leading `"graph"`
/// tag domain-separates it from node ids.
pub fn graph_id(
    name: &str,
    description: &str,
    created_ns: i64,
    nonce: u64,
    length: usize,
) -> HashId {
    HashId::derive(
        &[
            "graph",
            name,
            description,
            &created_ns.to_string(),
            &nonce.to_string(),
        ],
        length,
    )
}

fn domain_id(kind: &str, parts: &[&str], nonce: u64, length: usize) -> HashId {
    let mut canonical = Vec::with_capacity(parts.len() + 2);
    canonical.push(kind.to_owned());
    canonical.extend(parts.iter().map(|part| (*part).to_owned()));
    canonical.push(nonce.to_string());
    let borrowed: Vec<&str> = canonical.iter().map(String::as_str).collect();
    HashId::derive(&borrowed, length)
}

pub fn edge_id(graph: &str, from: &str, to: &str, nonce: u64, length: usize) -> HashId {
    domain_id("edge", &[graph, from, to], nonce, length)
}

pub fn log_entry_id(
    owner_kind: &str,
    owner_id: &str,
    seq: i64,
    nonce: u64,
    length: usize,
) -> HashId {
    domain_id(
        "log_entry",
        &[owner_kind, owner_id, &seq.to_string()],
        nonce,
        length,
    )
}

pub fn agent_address_id(
    name: &str,
    provider: &str,
    session: &str,
    created_ns: i64,
    nonce: u64,
    length: usize,
) -> HashId {
    domain_id(
        "agent_address",
        &[name, provider, session, &created_ns.to_string()],
        nonce,
        length,
    )
}

pub fn mail_id(name: &str, creator: &str, created_ns: i64, nonce: u64, length: usize) -> HashId {
    domain_id(
        "mail",
        &[name, creator, &created_ns.to_string()],
        nonce,
        length,
    )
}

pub fn mail_entry_id(mail: &str, from: &str, event_id: i64, nonce: u64, length: usize) -> HashId {
    domain_id(
        "mail_entry",
        &[mail, from, &event_id.to_string()],
        nonce,
        length,
    )
}

pub fn chat_id(name: &str, creator: &str, created_ns: i64, nonce: u64, length: usize) -> HashId {
    domain_id(
        "chat",
        &[name, creator, &created_ns.to_string()],
        nonce,
        length,
    )
}

pub fn chat_entry_id(chat: &str, from: &str, event_id: i64, nonce: u64, length: usize) -> HashId {
    domain_id(
        "chat_entry",
        &[chat, from, &event_id.to_string()],
        nonce,
        length,
    )
}

/// Smallest length in `[MIN_LEN, MAX_LEN]` whose estimated collision probability
/// stays at or below [`MAX_COLLISION_PROB`] for `count` existing ids. Birthday
/// paradox: `1 - exp(-count² / (2 · 36^length))`.
pub fn adaptive_length(count: u64) -> usize {
    let n = count as f64;
    for length in MIN_LEN..=MAX_LEN {
        let space = 36f64.powi(length as i32);
        let prob = 1.0 - (-(n * n) / (2.0 * space)).exp();
        if prob <= MAX_COLLISION_PROB {
            return length;
        }
    }
    MAX_LEN
}

fn base36(mut value: u128, length: usize) -> String {
    let modulus = 36u128.pow(length as u32);
    value %= modulus;
    let mut buf = vec![b'0'; length];
    for slot in buf.iter_mut().rev() {
        *slot = BASE36[(value % 36) as usize];
        value /= 36;
    }
    String::from_utf8(buf).expect("base36 alphabet is ascii")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derive_is_deterministic() {
        assert_eq!(
            HashId::derive(&["a", "b"], 6),
            HashId::derive(&["a", "b"], 6)
        );
    }

    #[test]
    fn derive_distinguishes_part_boundaries() {
        // The `|` join means ["a","b"] and ["ab"] must not collide.
        assert_ne!(HashId::derive(&["a", "b"], 8), HashId::derive(&["ab"], 8));
    }

    #[test]
    fn derive_length_and_alphabet() {
        for length in MIN_LEN..=MAX_LEN {
            let id = HashId::derive(&["something"], length);
            assert_eq!(id.as_str().len(), length);
            assert!(id.as_str().bytes().all(|b| BASE36.contains(&b)));
        }
    }

    #[test]
    fn node_id_changes_with_nonce() {
        let a = node_id("content", "actor", 1, 0, 6);
        let b = node_id("content", "actor", 1, 1, 6);
        assert_ne!(a, b, "bumping the nonce must yield a different id");
    }

    #[test]
    fn node_and_graph_ids_use_distinct_inputs() {
        // Same surface strings, different derivation, must not collide.
        let n = node_id("x", "y", 1, 0, 8);
        let g = graph_id("x", "y", 1, 0, 8);
        assert_ne!(n, g);
    }

    #[test]
    fn agent_mail_ids_are_domain_separated() {
        let edge = edge_id("g", "a", "b", 0, 8);
        let log = log_entry_id("graph", "g", 1, 0, 8);
        let address = agent_address_id("n", "codex", "s", 1, 0, 8);
        let mail = mail_id("n", "a", 1, 0, 8);
        let entry = mail_entry_id("m", "a", 1, 0, 8);
        let ids = [edge, log, address, mail, entry];
        for (i, left) in ids.iter().enumerate() {
            for right in ids.iter().skip(i + 1) {
                assert_ne!(left, right);
            }
        }
    }

    #[test]
    fn adaptive_length_grows_with_count() {
        assert_eq!(adaptive_length(0), MIN_LEN);
        assert_eq!(adaptive_length(1), MIN_LEN);
        // Monotonic non-decreasing, clamped to MAX_LEN.
        let mut prev = MIN_LEN;
        for &count in &[10, 1_000, 100_000, 10_000_000, 1_000_000_000] {
            let len = adaptive_length(count);
            assert!(len >= prev, "length must not shrink as count grows");
            assert!((MIN_LEN..=MAX_LEN).contains(&len));
            prev = len;
        }
        assert_eq!(adaptive_length(u64::MAX), MAX_LEN);
    }
}
