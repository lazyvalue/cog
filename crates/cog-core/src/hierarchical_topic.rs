//! Hierarchical Topic addressing and Chat domain contracts.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::{HashId, ResolvedReference};

pub const MAX_TOPIC_ADDRESS_BYTES: usize = 512;
pub const MAX_TOPIC_COMPONENT_BYTES: usize = 64;
pub const MAX_TOPIC_LEVELS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicAddressError {
    InvalidForm,
    InvalidComponent,
    ComponentTooLong,
    TooManyLevels,
    AddressTooLong,
}

impl fmt::Display for TopicAddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidForm => "topic address must be topic/path::leaf-key",
            Self::InvalidComponent => {
                "topic address components must be lowercase URL-safe identifiers"
            }
            Self::ComponentTooLong => "topic address components must be at most 64 bytes",
            Self::TooManyLevels => "topic address must contain at most 16 topic levels",
            Self::AddressTooLong => "topic address must be at most 512 bytes",
        })
    }
}

impl std::error::Error for TopicAddressError {}

fn validate_component(value: &str) -> Result<(), TopicAddressError> {
    if value.is_empty()
        || !value.as_bytes()[0].is_ascii_lowercase() && !value.as_bytes()[0].is_ascii_digit()
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        })
    {
        return Err(TopicAddressError::InvalidComponent);
    }
    if value.len() > MAX_TOPIC_COMPONENT_BYTES {
        return Err(TopicAddressError::ComponentTooLong);
    }
    Ok(())
}

/// A canonical derived Topic path without a leaf key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TopicPath(String);

impl TopicPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for TopicPath {
    type Err = TopicAddressError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.strip_prefix('%').unwrap_or(value);
        if value.is_empty() || value.len() > MAX_TOPIC_ADDRESS_BYTES || value.contains("::") {
            return Err(TopicAddressError::InvalidForm);
        }
        let components: Vec<_> = value.split('/').collect();
        if components.len() > MAX_TOPIC_LEVELS {
            return Err(TopicAddressError::TooManyLevels);
        }
        for component in components {
            validate_component(component)?;
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for TopicPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for TopicPath {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for TopicPath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// A canonical `topic/path::leaf-key` locator.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TopicAddress(String);

impl TopicAddress {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn topic_path(&self) -> &str {
        self.0.split_once("::").expect("validated address").0
    }

    pub fn leaf_key(&self) -> &str {
        self.0.split_once("::").expect("validated address").1
    }
}

impl FromStr for TopicAddress {
    type Err = TopicAddressError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.strip_prefix('%').unwrap_or(value);
        if value.len() > MAX_TOPIC_ADDRESS_BYTES {
            return Err(TopicAddressError::AddressTooLong);
        }
        let Some((path, key)) = value.split_once("::") else {
            return Err(TopicAddressError::InvalidForm);
        };
        if path.starts_with('%') || key.contains("::") || key.contains('/') {
            return Err(TopicAddressError::InvalidForm);
        }
        path.parse::<TopicPath>()?;
        validate_component(key)?;
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for TopicAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for TopicAddress {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for TopicAddress {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopicTargetKind {
    Graph,
    Bulletin,
    Chat,
}

impl fmt::Display for TopicTargetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Graph => "graph",
            Self::Bulletin => "bulletin",
            Self::Chat => "chat",
        })
    }
}

impl FromStr for TopicTargetKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "graph" => Ok(Self::Graph),
            "bulletin" => Ok(Self::Bulletin),
            "chat" => Ok(Self::Chat),
            _ => Err(format!("unsupported Topic target kind: {value}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicBinding {
    pub address: TopicAddress,
    pub kind: TopicTargetKind,
    pub object: HashId,
    pub created_at: i64,
    pub actor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tombstoned_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tombstoned_by: Option<String>,
}

impl TopicBinding {
    pub fn is_tombstoned(&self) -> bool {
        self.tombstoned_at.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicBindingSummary {
    pub address: TopicAddress,
    pub kind: TopicTargetKind,
    pub object: HashId,
    pub name: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicResolution {
    pub binding: TopicBinding,
    pub state: crate::ReferenceState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<Value>,
}

/// A stable object id or a Topic Address resolved at an API boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectLocator {
    Id(HashId),
    Topic(TopicAddress),
}

impl FromStr for ObjectLocator {
    type Err = TopicAddressError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.contains("::") {
            value.parse().map(Self::Topic)
        } else {
            Ok(Self::Id(HashId::from_stored(value)))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatEntry {
    pub id: HashId,
    pub event_id: i64,
    pub chat: HashId,
    pub from: HashId,
    pub at: i64,
    pub actor: String,
    pub content: Value,
    pub references: Vec<ResolvedReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMembership {
    pub chat: HashId,
    pub address: HashId,
    pub joined_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_at: Option<i64>,
    pub cursor: i64,
}

impl ChatMembership {
    pub fn is_active(&self) -> bool {
        self.left_at.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: HashId,
    pub name: String,
    pub creator: HashId,
    pub created_at: i64,
    pub addresses: Vec<TopicAddress>,
    pub members: Vec<HashId>,
    pub entries: Vec<ChatEntry>,
}
