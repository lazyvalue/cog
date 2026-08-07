//! Node status: a named status inhabiting one of three status types.
//!
//! Per spec-graph, readiness and completion key on the *type* (open / claimed /
//! closed), while the specific status carries the outcome. The inhabitant set is
//! fixed. This enum is the single source of the status→type map; `cog-store`
//! seeds its `statuses` lookup table from [`Status::ALL`].

use serde::{Deserialize, Serialize};

/// The three status types readiness and completion are defined on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusType {
    Open,
    Claimed,
    Closed,
}

impl StatusType {
    pub fn as_str(self) -> &'static str {
        match self {
            StatusType::Open => "open",
            StatusType::Claimed => "claimed",
            StatusType::Closed => "closed",
        }
    }
}

/// A node's status. The fixed inhabitants of the three status types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Claimed,
    Done,
    Failed,
    Abandoned,
}

impl Status {
    /// Every status, in a stable order; `cog-store` seeds the `statuses` table
    /// from this so the status→type map has one source.
    pub const ALL: [Status; 5] = [
        Status::Open,
        Status::Claimed,
        Status::Done,
        Status::Failed,
        Status::Abandoned,
    ];

    /// The status type this status inhabits.
    pub fn status_type(self) -> StatusType {
        match self {
            Status::Open => StatusType::Open,
            Status::Claimed => StatusType::Claimed,
            Status::Done | Status::Failed | Status::Abandoned => StatusType::Closed,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Claimed => "claimed",
            Status::Done => "done",
            Status::Failed => "failed",
            Status::Abandoned => "abandoned",
        }
    }

    /// Parse a status from its stored string.
    pub fn from_str(s: &str) -> Option<Status> {
        Status::ALL.into_iter().find(|st| st.as_str() == s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_inhabitants_map_to_closed_type() {
        assert_eq!(Status::Done.status_type(), StatusType::Closed);
        assert_eq!(Status::Failed.status_type(), StatusType::Closed);
        assert_eq!(Status::Abandoned.status_type(), StatusType::Closed);
    }

    #[test]
    fn open_and_claimed_map_to_their_own_types() {
        assert_eq!(Status::Open.status_type(), StatusType::Open);
        assert_eq!(Status::Claimed.status_type(), StatusType::Claimed);
    }

    #[test]
    fn str_round_trips_for_every_inhabitant() {
        for s in Status::ALL {
            assert_eq!(Status::from_str(s.as_str()), Some(s));
        }
        assert_eq!(Status::from_str("bogus"), None);
    }
}
