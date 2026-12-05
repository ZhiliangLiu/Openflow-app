use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CodeError {
    #[error("code is empty")]
    Empty,
    #[error("code is too long")]
    TooLong,
    #[error("code must have exactly two segments")]
    SegmentCount,
    #[error("code segment is invalid")]
    InvalidSegment,
}

const MAX_CODE_BYTES: usize = 96;

fn validate_code(text: &str) -> Result<(), CodeError> {
    if text.is_empty() {
        return Err(CodeError::Empty);
    }
    if text.len() > MAX_CODE_BYTES {
        return Err(CodeError::TooLong);
    }
    let mut segments = text.split('.');
    let Some(module) = segments.next() else {
        return Err(CodeError::SegmentCount);
    };
    let Some(name) = segments.next() else {
        return Err(CodeError::SegmentCount);
    };
    if segments.next().is_some() {
        return Err(CodeError::SegmentCount);
    }
    if !valid_segment(module) || !valid_segment(name) {
        return Err(CodeError::InvalidSegment);
    }
    Ok(())
}

fn valid_segment(segment: &str) -> bool {
    segment
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase())
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

macro_rules! code {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $name(Cow<'static, str>);

        impl $name {
            pub const fn from_static(value: &'static str) -> Self {
                Self(Cow::Borrowed(value))
            }

            pub fn parse(text: &str) -> Result<Self, CodeError> {
                validate_code(text)?;
                Ok(Self(Cow::Owned(text.to_owned())))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl FromStr for $name {
            type Err = CodeError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::parse(text)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct CodeVisitor;

                impl<'de> Visitor<'de> for CodeVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a string code")
                    }

                    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                        $name::parse(value).map_err(de::Error::custom)
                    }

                    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                        $name::parse(&value).map_err(de::Error::custom)
                    }
                }

                deserializer.deserialize_string(CodeVisitor)
            }
        }
    };
}

code!(ErrorCode);
code!(StageCode);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn codes_accept_two_lowercase_segments() {
        for code in [
            "workspace.path_outside_root",
            "local_models.downloading",
            "a.b",
            "a1_.b2_",
        ] {
            assert!(ErrorCode::parse(code).is_ok());
            assert!(StageCode::parse(code).is_ok());
        }

        let code = format!("a.{}", "b".repeat(94));
        assert_eq!(code.len(), 96);
        assert!(ErrorCode::parse(&code).is_ok());
        assert!(StageCode::parse(&code).is_ok());
    }

    #[test]
    fn codes_reject_invalid_shapes() {
        assert_eq!(ErrorCode::parse(""), Err(CodeError::Empty));
        assert_eq!(StageCode::parse(""), Err(CodeError::Empty));

        let too_long = format!("a.{}", "b".repeat(95));
        assert_eq!(too_long.len(), 97);
        assert_eq!(ErrorCode::parse(&too_long), Err(CodeError::TooLong));
        assert_eq!(StageCode::parse(&too_long), Err(CodeError::TooLong));

        for code in ["agent", "a.b.c"] {
            assert_eq!(ErrorCode::parse(code), Err(CodeError::SegmentCount));
            assert_eq!(StageCode::parse(code), Err(CodeError::SegmentCount));
        }

        for code in [
            "agent.",
            ".agent",
            "Agent.x",
            "agent.x y",
            "agent-x.y",
            "1agent.x",
            "agent._x",
        ] {
            assert_eq!(ErrorCode::parse(code), Err(CodeError::InvalidSegment));
            assert_eq!(StageCode::parse(code), Err(CodeError::InvalidSegment));
        }
    }

    #[test]
    fn static_and_parsed_codes_are_equal_and_hash_equal() {
        let static_code = ErrorCode::from_static("a.b");
        let parsed_code = ErrorCode::parse("a.b").unwrap();
        assert_eq!(static_code, parsed_code);
        let mut codes = HashSet::new();
        codes.insert(static_code);
        codes.insert(parsed_code);
        assert_eq!(codes.len(), 1);

        let static_stage = StageCode::from_static("a.b");
        let parsed_stage = StageCode::parse("a.b").unwrap();
        assert_eq!(static_stage, parsed_stage);
        let mut stages = HashSet::new();
        stages.insert(static_stage);
        stages.insert(parsed_stage);
        assert_eq!(stages.len(), 1);
    }

    #[test]
    fn code_errors_do_not_echo_input() {
        let code_error = ErrorCode::parse("PRIVATE_MARKER").unwrap_err();
        assert!(!code_error.to_string().contains("PRIVATE_MARKER"));
        let stage_error = StageCode::parse("PRIVATE_MARKER").unwrap_err();
        assert!(!stage_error.to_string().contains("PRIVATE_MARKER"));
    }

    #[test]
    fn logging_error_code_samples_match() {
        for code in [
            "workspace.path_outside_root",
            "local_models.model_unavailable",
        ] {
            assert!(ErrorCode::parse(code).is_ok());
            assert!(StageCode::parse(code).is_ok());
        }

        for code in [
            "PRIVATE_MARKER",
            "/private/path",
            "https://example.test/?key=synthetic",
            "a.b.c",
            "Agent.provider_error",
            "agent.provider error",
            "agent.",
            ".agent",
            "agent.provider_error,",
        ] {
            assert!(ErrorCode::parse(code).is_err());
            assert!(StageCode::parse(code).is_err());
        }
    }

    #[test]
    fn stage_code_deserialization_rejects_invalid() {
        let valid: StageCode = serde_json::from_str("\"a.b\"").unwrap();
        assert_eq!(valid, StageCode::parse("a.b").unwrap());
        assert!(serde_json::from_str::<StageCode>("\"Bad\"").is_err());
    }
}
