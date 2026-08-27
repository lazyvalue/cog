//! Note topic validation.
//!
//! A topic is a free-form label cog never interprets. This is the single gate the
//! CLI pre-check and the store write both call: non-empty after trimming, at most
//! 64 characters, and free of newlines.

/// Maximum topic length, in characters (not bytes).
pub const MAX_TOPIC_LEN: usize = 64;

/// Why a topic was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopicError {
    /// Empty after trimming surrounding whitespace.
    Empty,
    /// More than [`MAX_TOPIC_LEN`] characters.
    TooLong,
    /// Contains a newline.
    Newline,
    /// Is not a member of the configured topic allowlist.
    NotAllowed(String),
}

impl std::fmt::Display for TopicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TopicError::Empty => f.write_str("topic must not be empty"),
            TopicError::TooLong => {
                write!(f, "topic must be at most {MAX_TOPIC_LEN} characters")
            }
            TopicError::Newline => f.write_str("topic must not contain a newline"),
            TopicError::NotAllowed(topic) => {
                write!(f, "topic {topic:?} is not in the configured valid topics")
            }
        }
    }
}

impl std::error::Error for TopicError {}

/// Validate a note topic. The single topic gate: rejects empty-after-trim, over
/// [`MAX_TOPIC_LEN`] characters, or containing a newline. The topic is stored
/// verbatim; this only gates, it does not trim.
pub fn validate_topic(topic: &str) -> Result<(), TopicError> {
    if topic.trim().is_empty() {
        return Err(TopicError::Empty);
    }
    if topic.chars().count() > MAX_TOPIC_LEN {
        return Err(TopicError::TooLong);
    }
    if topic.contains('\n') {
        return Err(TopicError::Newline);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_topic_passes() {
        assert_eq!(validate_topic("deviation"), Ok(()));
    }

    #[test]
    fn empty_string_fails() {
        assert_eq!(validate_topic(""), Err(TopicError::Empty));
    }

    #[test]
    fn whitespace_only_fails() {
        assert_eq!(validate_topic("   \t "), Err(TopicError::Empty));
    }

    #[test]
    fn exactly_64_chars_passes() {
        let topic = "a".repeat(64);
        assert_eq!(validate_topic(&topic), Ok(()));
    }

    #[test]
    fn sixty_five_chars_fails() {
        let topic = "a".repeat(65);
        assert_eq!(validate_topic(&topic), Err(TopicError::TooLong));
    }

    #[test]
    fn embedded_newline_fails() {
        assert_eq!(validate_topic("one\ntwo"), Err(TopicError::Newline));
    }
}
