use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use serde::de::value::MapAccessDeserializer;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};

use crate::code::ErrorCode;
use crate::id::ErrorId;

const MAX_PARAMS: usize = 16;
const MAX_PARAM_KEY_BYTES: usize = 48;
const MAX_PARAM_TEXT_CHARS: usize = 256;
const MAX_EXTERNAL_MESSAGE_CHARS: usize = 1024;
const MAX_CAUSES: usize = 8;

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ParamValue {
    Text(String),
    Integer(i64),
    Bool(bool),
}

impl From<String> for ParamValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for ParamValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<i64> for ParamValue {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<bool> for ParamValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl Serialize for ParamValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(value) => serializer.serialize_str(value),
            Self::Integer(value) => serializer.serialize_i64(*value),
            Self::Bool(value) => serializer.serialize_bool(*value),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ExternalMessage(String);

impl ExternalMessage {
    pub fn new(text: &str) -> Option<Self> {
        let message: String = text
            .chars()
            .filter(|character| *character == '\n' || !removable(*character))
            .take(MAX_EXTERNAL_MESSAGE_CHARS)
            .collect();
        if message.is_empty() {
            None
        } else {
            Some(Self(message))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ExternalMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ExternalMessage([redacted])")
    }
}

impl Serialize for ExternalMessage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

fn valid_param_key(key: &str) -> bool {
    if key.is_empty() || key.len() > MAX_PARAM_KEY_BYTES {
        return false;
    }
    let mut bytes = key.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn removable(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{2028}'
                | '\u{2029}'
                | '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{00AD}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200D}'
                | '\u{2060}'..='\u{2064}'
                | '\u{206A}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

fn truncate_owned_text(text: String) -> String {
    text.chars()
        .filter(|character| !removable(*character))
        .take(MAX_PARAM_TEXT_CHARS)
        .collect()
}

fn insert_param(params: &mut BTreeMap<String, ParamValue>, key: &str, value: ParamValue) {
    if !valid_param_key(key) {
        return;
    }
    let value = match value {
        ParamValue::Text(text) => ParamValue::Text(truncate_owned_text(text)),
        ParamValue::Integer(value) => ParamValue::Integer(value),
        ParamValue::Bool(value) => ParamValue::Bool(value),
    };
    if let Some(existing) = params.get_mut(key) {
        *existing = value;
        return;
    }
    if params.len() < MAX_PARAMS {
        params.insert(key.to_owned(), value);
    }
}

struct ParamValueFields {
    value: Option<ParamValue>,
}

struct ParamValueVisitor;

impl<'de> Visitor<'de> for ParamValueVisitor {
    type Value = ParamValueFields;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string, integer or boolean parameter value")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(ParamValueFields {
            value: Some(ParamValue::Text(value.to_owned())),
        })
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(ParamValueFields {
            value: Some(ParamValue::Text(value)),
        })
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(ParamValueFields {
            value: Some(ParamValue::Bool(value)),
        })
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(ParamValueFields {
            value: Some(ParamValue::Integer(value)),
        })
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(ParamValueFields {
            value: i64::try_from(value).ok().map(ParamValue::Integer),
        })
    }

    fn visit_f64<E: de::Error>(self, _value: f64) -> Result<Self::Value, E> {
        Ok(ParamValueFields { value: None })
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(ParamValueFields { value: None })
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        while sequence.next_element::<IgnoredAny>()?.is_some() {}
        Ok(ParamValueFields { value: None })
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(ParamValueFields { value: None })
    }
}

impl<'de> Deserialize<'de> for ParamValueFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ParamValueVisitor)
    }
}

struct ParamKey(Option<String>);

struct ParamKeyVisitor;

impl<'de> Visitor<'de> for ParamKeyVisitor {
    type Value = ParamKey;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a parameter key")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(ParamKey(if valid_param_key(value) {
            Some(value.to_owned())
        } else {
            None
        }))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(ParamKey(if valid_param_key(&value) {
            Some(value)
        } else {
            None
        }))
    }
}

impl<'de> Deserialize<'de> for ParamKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_string(ParamKeyVisitor)
    }
}

struct ParamsVisitor;

impl<'de> Visitor<'de> for ParamsVisitor {
    type Value = BTreeMap<String, ParamValue>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map of parameter values")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut params = BTreeMap::new();
        while let Some(key) = map.next_key::<ParamKey>()? {
            let candidate = map.next_value::<ParamValueFields>()?;
            if let (Some(key), Some(value)) = (key.0, candidate.value) {
                insert_param(&mut params, &key, value);
            }
        }
        Ok(params)
    }
}

fn deserialize_params<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, ParamValue>, D::Error> {
    deserializer.deserialize_map(ParamsVisitor)
}

struct ExternalMessageVisitor;

impl<'de> Visitor<'de> for ExternalMessageVisitor {
    type Value = Option<ExternalMessage>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(ExternalMessage::new(value))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(ExternalMessage::new(&value))
    }
}

fn deserialize_external_message<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ExternalMessage>, D::Error> {
    deserializer.deserialize_string(ExternalMessageVisitor)
}

struct CausesVisitor;

impl<'de> Visitor<'de> for CausesVisitor {
    type Value = Vec<ErrorCode>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a sequence of error codes")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut causes = Vec::new();
        while let Some(code) = sequence.next_element::<ErrorCode>()? {
            if causes.len() < MAX_CAUSES {
                causes.push(code);
            }
        }
        Ok(causes)
    }
}

fn deserialize_causes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ErrorCode>, D::Error> {
    deserializer.deserialize_seq(CausesVisitor)
}

#[derive(Deserialize)]
struct RawAppError {
    id: ErrorId,
    code: ErrorCode,
    #[serde(default)]
    retryable: bool,
    #[serde(default, deserialize_with = "deserialize_params")]
    params: BTreeMap<String, ParamValue>,
    #[serde(default, deserialize_with = "deserialize_external_message")]
    external_message: Option<ExternalMessage>,
    #[serde(default, deserialize_with = "deserialize_causes")]
    causes: Vec<ErrorCode>,
}

struct AppErrorInner {
    id: ErrorId,
    code: ErrorCode,
    retryable: bool,
    params: BTreeMap<String, ParamValue>,
    external_message: Option<ExternalMessage>,
    causes: Vec<ErrorCode>,
    source: Option<Box<dyn Error + Send + Sync + 'static>>,
}

#[derive(Clone)]
pub struct AppError(Arc<AppErrorInner>);

impl AppError {
    pub fn new(code: ErrorCode) -> Self {
        Self::builder(code).build()
    }

    pub fn builder(code: ErrorCode) -> AppErrorBuilder {
        AppErrorBuilder {
            code,
            retryable: false,
            params: BTreeMap::new(),
            external_message: None,
            causes: Vec::new(),
            source: None,
        }
    }

    pub fn id(&self) -> &ErrorId {
        &self.0.id
    }

    pub fn code(&self) -> &ErrorCode {
        &self.0.code
    }

    pub fn retryable(&self) -> bool {
        self.0.retryable
    }

    pub fn params(&self) -> &BTreeMap<String, ParamValue> {
        &self.0.params
    }

    pub fn external_message(&self) -> Option<&ExternalMessage> {
        self.0.external_message.as_ref()
    }

    pub fn causes(&self) -> &[ErrorCode] {
        &self.0.causes
    }
}

pub struct AppErrorBuilder {
    code: ErrorCode,
    retryable: bool,
    params: BTreeMap<String, ParamValue>,
    external_message: Option<ExternalMessage>,
    causes: Vec<ErrorCode>,
    source: Option<Box<dyn Error + Send + Sync + 'static>>,
}

impl AppErrorBuilder {
    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn param(mut self, key: &str, value: impl Into<ParamValue>) -> Self {
        insert_param(&mut self.params, key, value.into());
        self
    }

    pub fn external_message(mut self, text: &str) -> Self {
        self.external_message = ExternalMessage::new(text);
        self
    }

    pub fn cause(mut self, code: ErrorCode) -> Self {
        if self.causes.len() < MAX_CAUSES {
            self.causes.push(code);
        }
        self
    }

    pub fn source(mut self, source: impl Error + Send + Sync + 'static) -> Self {
        self.source = Some(Box::new(source));
        self
    }

    pub fn build(self) -> AppError {
        AppError(Arc::new(AppErrorInner {
            id: ErrorId::new(),
            code: self.code,
            retryable: self.retryable,
            params: self.params,
            external_message: self.external_message,
            causes: self.causes,
            source: self.source,
        }))
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.code(), self.id())
    }
}

impl fmt::Debug for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppError")
            .field("id", &self.0.id)
            .field("code", &self.0.code)
            .field("retryable", &self.0.retryable)
            .field("causes", &self.0.causes)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppErrorBuilder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppErrorBuilder")
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}

impl Error for AppError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.0
            .source
            .as_ref()
            .map(|source| &**source as &(dyn Error + 'static))
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("id", &self.0.id)?;
        map.serialize_entry("code", &self.0.code)?;
        if self.0.retryable {
            map.serialize_entry("retryable", &self.0.retryable)?;
        }
        if !self.0.params.is_empty() {
            map.serialize_entry("params", &self.0.params)?;
        }
        if let Some(message) = &self.0.external_message {
            map.serialize_entry("external_message", message)?;
        }
        if !self.0.causes.is_empty() {
            map.serialize_entry("causes", &self.0.causes)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for AppError {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AppErrorVisitor;

        impl<'de> Visitor<'de> for AppErrorVisitor {
            type Value = AppError;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an error object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                let raw = RawAppError::deserialize(MapAccessDeserializer::new(map))?;
                Ok(AppError(Arc::new(AppErrorInner {
                    id: raw.id,
                    code: raw.code,
                    retryable: raw.retryable,
                    params: raw.params,
                    external_message: raw.external_message,
                    causes: raw.causes,
                    source: None,
                })))
            }
        }

        deserializer.deserialize_map(AppErrorVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    fn test_code() -> ErrorCode {
        ErrorCode::from_static("types.test")
    }

    fn valid_id() -> &'static str {
        "423a8e7c-fe86-4fa2-afe6-350d64aff801"
    }

    #[derive(Debug)]
    struct SourceError;

    impl fmt::Display for SourceError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("SOURCE_MARKER")
        }
    }

    impl Error for SourceError {}

    #[test]
    fn app_error_is_one_pointer_wide() {
        assert_eq!(
            std::mem::size_of::<AppError>(),
            std::mem::size_of::<usize>()
        );
    }

    #[test]
    fn builder_drops_invalid_keys_and_caps_param_count() {
        let long_key = "a".repeat(49);
        let mut builder = AppError::builder(test_code());
        for key in ["Bad", "", long_key.as_str(), "a-b"] {
            builder = builder.param(key, 1_i64);
        }
        for index in 0..20 {
            builder = builder.param(&format!("k{index:02}"), index as i64);
        }
        let error = builder.param("k00", 99_i64).build();
        assert_eq!(error.params().len(), 16);
        for index in 0..16 {
            assert!(error.params().contains_key(&format!("k{index:02}")));
        }
        for index in 16..20 {
            assert!(!error.params().contains_key(&format!("k{index:02}")));
        }
        assert_eq!(error.params().get("k00"), Some(&ParamValue::Integer(99)));
    }

    #[test]
    fn builder_truncates_text_without_splitting_characters() {
        let text = "中".repeat(300);
        let error = AppError::builder(test_code()).param("text", text).build();
        let Some(ParamValue::Text(text)) = error.params().get("text") else {
            panic!("parameter is not text");
        };
        assert_eq!(text.chars().count(), 256);
        assert!(text.chars().all(|character| character == '中'));
    }

    #[test]
    fn external_message_strips_controls_then_truncates() {
        let message = ExternalMessage::new("a\r\nb\t\u{0}c").unwrap();
        assert_eq!(message.as_str(), "a\nbc");

        let input = format!("{}{}", "\u{0}".repeat(1024), "中".repeat(1100));
        let message = ExternalMessage::new(&input).unwrap();
        assert_eq!(message.as_str().chars().count(), 1024);
        assert!(message.as_str().chars().all(|character| character == '中'));

        assert!(ExternalMessage::new("\r\t\u{0}").is_none());
        let error = AppError::builder(test_code())
            .external_message("\r\t\u{0}")
            .build();
        assert!(error.external_message().is_none());
    }

    #[test]
    fn param_text_strips_controls_and_format_characters() {
        let error = AppError::builder(test_code())
            .param("text", "a\nb\u{202E}c\u{200B}d\u{2028}e")
            .build();
        assert_eq!(
            error.params().get("text"),
            Some(&ParamValue::Text("abcde".to_owned()))
        );

        let text = format!("{}{}", "\u{200B}".repeat(10), "中".repeat(300));
        let error = AppError::builder(test_code()).param("text", text).build();
        let Some(ParamValue::Text(text)) = error.params().get("text") else {
            panic!("parameter is not text");
        };
        assert_eq!(text.chars().count(), 256);
        assert!(text.chars().all(|character| character == '中'));
    }

    #[test]
    fn external_message_strips_format_and_separator_characters() {
        let message =
            ExternalMessage::new("x\u{202E}y\u{200B}z\u{FEFF}\u{2028}w\u{E0041}").unwrap();
        assert_eq!(message.as_str(), "xyzw");
        assert!(ExternalMessage::new("\u{202E}\u{200B}").is_none());
        assert_eq!(ExternalMessage::new("a\nb").unwrap().as_str(), "a\nb");
    }

    #[test]
    fn external_message_debug_is_redacted() {
        let message = ExternalMessage::new("SECRET_MARKER").unwrap();
        assert_eq!(format!("{message:?}"), "ExternalMessage([redacted])");
    }

    #[test]
    fn builder_caps_causes_at_eight() {
        let mut builder = AppError::builder(test_code());
        for index in 0..10 {
            builder = builder.cause(ErrorCode::parse(&format!("types.cause{index}")).unwrap());
        }
        let error = builder.build();
        assert_eq!(error.causes().len(), 8);
        let expected = (0..8)
            .map(|index| ErrorCode::parse(&format!("types.cause{index}")).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(error.causes(), expected.as_slice());
    }

    #[test]
    fn display_and_debug_hide_private_fields() {
        let builder = AppError::builder(test_code())
            .param("text", "PARAM_MARKER")
            .external_message("EXTERNAL_MARKER")
            .source(SourceError);
        let builder_debug = format!("{builder:?}");
        assert!(!builder_debug.contains("PARAM_MARKER"));
        assert!(!builder_debug.contains("EXTERNAL_MARKER"));
        assert!(!builder_debug.contains("SOURCE_MARKER"));

        let error = builder.build();
        assert_eq!(
            error.to_string(),
            format!("{} ({})", error.code(), error.id())
        );
        let error_debug = format!("{error:?}");
        assert!(!error_debug.contains("PARAM_MARKER"));
        assert!(!error_debug.contains("EXTERNAL_MARKER"));
        assert!(!error_debug.contains("SOURCE_MARKER"));
        assert!(!error.to_string().contains("PARAM_MARKER"));
        assert!(!error.to_string().contains("EXTERNAL_MARKER"));
        assert!(!error.to_string().contains("SOURCE_MARKER"));
    }

    #[test]
    fn clone_shares_source() {
        let error = AppError::builder(test_code()).source(SourceError).build();
        let clone = error.clone();
        let original_source = error.source().unwrap();
        let cloned_source = clone.source().unwrap();
        assert!(std::ptr::addr_eq(original_source, cloned_source));
    }

    #[test]
    fn serialize_omits_defaults() {
        let error = AppError::new(test_code());
        let value = serde_json::to_value(&error).unwrap();
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 2);
        assert!(object.contains_key("id"));
        assert!(object.contains_key("code"));
    }

    #[test]
    fn deserialize_keeps_valid_params_and_drops_others() {
        let input = r#"{
            "id": "423a8e7c-fe86-4fa2-afe6-350d64aff801",
            "code": "types.test",
            "params": {
                "count": 3,
                "delta": -2,
                "ok": true,
                "name": "x",
                "ratio": 1.5,
                "none": null,
                "list": [1],
                "object": {"a": 1},
                "huge": 18446744073709551615
            }
        }"#;
        let error: AppError = serde_json::from_str(input).unwrap();
        assert_eq!(error.params().len(), 4);
        assert_eq!(error.params().get("count"), Some(&ParamValue::Integer(3)));
        assert_eq!(error.params().get("delta"), Some(&ParamValue::Integer(-2)));
        assert_eq!(error.params().get("ok"), Some(&ParamValue::Bool(true)));
        assert_eq!(
            error.params().get("name"),
            Some(&ParamValue::Text("x".to_owned()))
        );
        assert!(!error.params().contains_key("ratio"));
        assert!(!error.params().contains_key("none"));
        assert!(!error.params().contains_key("list"));
        assert!(!error.params().contains_key("object"));
        assert!(!error.params().contains_key("huge"));
    }

    #[test]
    fn deserialize_rejects_invalid_identity() {
        let invalid_id = r#"{"id": "chat_1", "code": "types.test"}"#;
        assert!(serde_json::from_str::<AppError>(invalid_id).is_err());

        let invalid_code = format!(r#"{{"id": "{}", "code": "Bad"}}"#, valid_id());
        assert!(serde_json::from_str::<AppError>(&invalid_code).is_err());

        let causes = (0..8)
            .map(|index| format!("\"types.cause{index}\""))
            .chain(std::iter::once("\"Bad\"".to_owned()))
            .collect::<Vec<_>>()
            .join(",");
        let invalid_cause = format!(
            r#"{{"id": "{}", "code": "types.test", "causes": [{}]}}"#,
            valid_id(),
            causes
        );
        assert!(serde_json::from_str::<AppError>(&invalid_cause).is_err());

        let missing_id = r#"{"code": "types.test"}"#;
        assert!(serde_json::from_str::<AppError>(missing_id).is_err());
    }

    #[test]
    fn deserialize_ignores_unknown_fields_and_has_no_source() {
        let input = r#"{
            "id": "423a8e7c-fe86-4fa2-afe6-350d64aff801",
            "code": "types.test",
            "future_field": {"nested": [1, 2]}
        }"#;
        let error: AppError = serde_json::from_str(input).unwrap();
        assert!(error.source().is_none());
    }

    #[test]
    fn deserialize_applies_limits_without_reordering_input() {
        let long_text = "中".repeat(300);
        let mut entries = Vec::new();
        for index in (0..17).rev() {
            if index == 15 {
                entries.push(format!("\"k{index:02}\":\"{long_text}\""));
            } else {
                entries.push(format!("\"k{index:02}\":{index}"));
            }
        }
        entries.push("\"Bad\":1".to_owned());
        entries.push("\"k16\":99".to_owned());
        entries.push("\"k16\":1.5".to_owned());
        let params = entries.join(",");
        let causes = (0..9)
            .map(|index| format!("\"types.cause{index}\""))
            .collect::<Vec<_>>()
            .join(",");
        let external_message = "中".repeat(1100);
        let input = format!(
            r#"{{"id": "{}", "code": "types.test", "params": {{{params}}}, "external_message": "{external_message}", "causes": [{causes}]}}"#,
            valid_id()
        );

        let error: AppError = serde_json::from_str(&input).unwrap();
        assert_eq!(error.params().len(), 16);
        assert!(!error.params().contains_key("k00"));
        for index in 1..15 {
            assert_eq!(
                error.params().get(&format!("k{index:02}")),
                Some(&ParamValue::Integer(index))
            );
        }
        let Some(ParamValue::Text(text)) = error.params().get("k15") else {
            panic!("parameter is not text");
        };
        assert_eq!(text.chars().count(), 256);
        assert!(text.chars().all(|character| character == '中'));
        assert_eq!(error.params().get("k16"), Some(&ParamValue::Integer(99)));
        assert_eq!(
            error.external_message().unwrap().as_str().chars().count(),
            1024
        );
        assert_eq!(error.causes().len(), 8);
        for index in 0..8 {
            assert_eq!(
                error.causes()[index],
                ErrorCode::parse(&format!("types.cause{index}")).unwrap()
            );
        }
    }

    #[test]
    fn deserialize_rejects_invalid_top_level_fields() {
        let id = valid_id();
        let invalid_inputs = [
            "[]".to_owned(),
            format!(r#"{{"id": "{id}"}}"#),
            format!(r#"{{"id": "{id}", "id": "{id}", "code": "types.test"}}"#),
            format!(
                r#"{{"id": "{id}", "code": "types.test", "external_message": "", "external_message": "x"}}"#
            ),
            format!(r#"{{"id": "{id}", "code": "types.test", "params": []}}"#),
            format!(r#"{{"id": "{id}", "code": "types.test", "retryable": null}}"#),
            format!(r#"{{"id": "{id}", "code": "types.test", "params": null}}"#),
            format!(r#"{{"id": "{id}", "code": "types.test", "external_message": null}}"#),
            format!(r#"{{"id": "{id}", "code": "types.test", "causes": null}}"#),
        ];
        for input in invalid_inputs {
            assert!(serde_json::from_str::<AppError>(&input).is_err(), "{input}");
        }
    }
}
