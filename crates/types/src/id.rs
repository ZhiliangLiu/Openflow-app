use std::fmt;
use std::str::FromStr;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IdentifierError {
    #[error("identifier is empty")]
    Empty,
    #[error("identifier contains a forbidden character")]
    InvalidCharacter,
    #[error("identifier is not a UUID")]
    InvalidUuid,
}

fn validate_safe_identifier(text: &str) -> Result<(), IdentifierError> {
    if text.is_empty() {
        return Err(IdentifierError::Empty);
    }
    if !text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(IdentifierError::InvalidCharacter);
    }
    Ok(())
}

fn validate_uuid(text: &str) -> Result<(), IdentifierError> {
    if text.is_empty() {
        return Err(IdentifierError::Empty);
    }
    if text.len() != 36 {
        return Err(IdentifierError::InvalidUuid);
    }
    let valid = text.bytes().enumerate().all(|(index, byte)| {
        if matches!(index, 8 | 13 | 18 | 23) {
            byte == b'-'
        } else {
            byte.is_ascii_hexdigit()
        }
    });
    if valid {
        Ok(())
    } else {
        Err(IdentifierError::InvalidUuid)
    }
}

macro_rules! identifier {
    ($name:ident, $validate:path) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new() -> Self {
                Self(uuid::Uuid::new_v4().to_string())
            }

            pub fn parse(text: &str) -> Result<Self, IdentifierError> {
                $validate(text)?;
                Ok(Self(text.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = IdentifierError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::parse(text)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct IdentifierVisitor;

                impl<'de> Visitor<'de> for IdentifierVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a string identifier")
                    }

                    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                        $name::parse(value).map_err(de::Error::custom)
                    }

                    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                        $name::parse(&value).map_err(de::Error::custom)
                    }
                }

                deserializer.deserialize_string(IdentifierVisitor)
            }
        }
    };
}

identifier!(TaskId, validate_uuid);
identifier!(SessionId, validate_safe_identifier);
identifier!(RunId, validate_uuid);
identifier!(ErrorId, validate_uuid);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_identifiers_are_lowercase_uuid_v4_and_parse_back() {
        let task_id = TaskId::new();
        assert_eq!(task_id.as_str().len(), 36);
        assert!(
            !task_id
                .as_str()
                .chars()
                .any(|character| character.is_ascii_uppercase())
        );
        assert_eq!(task_id.as_str().as_bytes().get(14), Some(&b'4'));
        assert_eq!(TaskId::parse(task_id.as_str()), Ok(task_id.clone()));

        let session_id = SessionId::new();
        assert_eq!(session_id.as_str().len(), 36);
        assert!(
            !session_id
                .as_str()
                .chars()
                .any(|character| character.is_ascii_uppercase())
        );
        assert_eq!(session_id.as_str().as_bytes().get(14), Some(&b'4'));
        assert_eq!(
            SessionId::parse(session_id.as_str()),
            Ok(session_id.clone())
        );

        let run_id = RunId::new();
        assert_eq!(run_id.as_str().len(), 36);
        assert!(
            !run_id
                .as_str()
                .chars()
                .any(|character| character.is_ascii_uppercase())
        );
        assert_eq!(run_id.as_str().as_bytes().get(14), Some(&b'4'));
        assert_eq!(RunId::parse(run_id.as_str()), Ok(run_id.clone()));

        let error_id = ErrorId::new();
        assert_eq!(error_id.as_str().len(), 36);
        assert!(
            !error_id
                .as_str()
                .chars()
                .any(|character| character.is_ascii_uppercase())
        );
        assert_eq!(error_id.as_str().as_bytes().get(14), Some(&b'4'));
        assert_eq!(ErrorId::parse(error_id.as_str()), Ok(error_id.clone()));
    }

    #[test]
    fn identifiers_accept_uuid_and_session_shapes_verbatim() {
        fn assert_round_trip<T, F>(text: &str, parse: F)
        where
            T: AsRef<str> + PartialEq + std::fmt::Debug,
            F: Fn(&str) -> Result<T, IdentifierError>,
        {
            let parsed = parse(text).unwrap();
            assert_eq!(parsed.as_ref(), text);
            assert_eq!(parse(parsed.as_ref()).unwrap(), parsed);
        }

        let uuid = "423A8E7C-fe86-4fa2-afe6-350d64aff801";
        assert_round_trip(uuid, TaskId::parse);
        assert_round_trip(uuid, RunId::parse);
        assert_round_trip(uuid, ErrorId::parse);

        assert_round_trip("chat_2025-01-01", SessionId::parse);
        assert_round_trip("a", SessionId::parse);
        let long_session = "a".repeat(129);
        assert_round_trip(&long_session, SessionId::parse);
    }

    #[test]
    fn identifiers_reject_unsafe_input() {
        assert_eq!(TaskId::parse(""), Err(IdentifierError::Empty));
        assert_eq!(SessionId::parse(""), Err(IdentifierError::Empty));
        assert_eq!(RunId::parse(""), Err(IdentifierError::Empty));
        assert_eq!(ErrorId::parse(""), Err(IdentifierError::Empty));

        for value in [".", "..", "a/b", "a\\b", "a b", "chat.jsonl", "会话", "a\n"] {
            assert_eq!(
                SessionId::parse(value),
                Err(IdentifierError::InvalidCharacter)
            );
        }

        let long_identifier = "a".repeat(129);
        for value in [
            "chat_2025-01-01",
            "a",
            "a/b",
            "423a8e7cfe864fa2afe6350d64aff801",
            long_identifier.as_str(),
        ] {
            assert_eq!(TaskId::parse(value), Err(IdentifierError::InvalidUuid));
            assert_eq!(RunId::parse(value), Err(IdentifierError::InvalidUuid));
        }
    }

    #[test]
    fn error_id_accepts_only_hyphenated_uuid() {
        assert!(ErrorId::parse("423a8e7c-fe86-4fa2-afe6-350d64aff801").is_ok());
        assert!(ErrorId::parse("423A8E7C-FE86-4FA2-AFE6-350D64AFF801").is_ok());
        for value in [
            "chat_1",
            "423a8e7cfe864fa2afe6350d64aff801",
            "{423a8e7c-fe86-4fa2-afe6-350d64aff801}",
            "urn:uuid:423a8e7c-fe86-4fa2-afe6-350d64aff801",
        ] {
            assert_eq!(ErrorId::parse(value), Err(IdentifierError::InvalidUuid));
        }
        assert_eq!(ErrorId::parse(""), Err(IdentifierError::Empty));
    }

    #[test]
    fn identifier_errors_do_not_echo_input() {
        let task_error = TaskId::parse("PRIVATE_MARKER/x").unwrap_err();
        assert!(!task_error.to_string().contains("PRIVATE_MARKER"));
        let session_error = SessionId::parse("PRIVATE_MARKER/x").unwrap_err();
        assert!(!session_error.to_string().contains("PRIVATE_MARKER"));
    }
}
