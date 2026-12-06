use std::error::Error;

use serde::Serialize;
use serde::de::DeserializeOwned;
use types::{
    AppError, AppErrorBuilder, CancellationToken, CodeError, ErrorCode, ErrorId, ExternalMessage,
    IdentifierError, ParamValue, RunId, SessionId, StageCode, TaskEvent, TaskId, TaskProgress,
};

fn assert_send_sync<T: Send + Sync + 'static>() {}

fn assert_string_round_trip<T>(value: T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug + AsRef<str>,
{
    let serialized = serde_json::to_value(&value).unwrap();
    assert_eq!(serialized.as_str(), Some(value.as_ref()));
    let parsed: T = serde_json::from_value(serialized).unwrap();
    assert_eq!(parsed, value);
}

#[test]
fn app_error_wire_shape_full() {
    let error = AppError::builder(ErrorCode::from_static("providers.rate_limited"))
        .retryable(true)
        .param("limit", 3_i64)
        .param("status", "busy")
        .param("partial", false)
        .external_message("quota exceeded")
        .cause(ErrorCode::from_static("providers.rate_limited"))
        .build();
    let value = serde_json::to_value(&error).unwrap();
    insta::with_settings!({sort_maps => true}, {
        insta::assert_json_snapshot!(value, { ".id" => "[id]" });
    });

    let restored: AppError = serde_json::from_value(serde_json::to_value(&error).unwrap()).unwrap();
    assert_eq!(restored.id(), error.id());
    assert_eq!(restored.code(), error.code());
    assert_eq!(restored.retryable(), error.retryable());
    assert_eq!(restored.params(), error.params());
    assert_eq!(restored.external_message(), error.external_message());
    assert_eq!(restored.causes(), error.causes());
    assert!(restored.source().is_none());
}

#[test]
fn app_error_wire_shape_minimal() {
    let error = AppError::new(ErrorCode::from_static("types.minimal"));
    insta::with_settings!({sort_maps => true}, {
        insta::assert_json_snapshot!(serde_json::to_value(&error).unwrap(), { ".id" => "[id]" });
    });
}

#[test]
fn identifiers_and_codes_round_trip_as_strings() {
    assert_string_round_trip(TaskId::parse("423A8E7C-fe86-4fa2-afe6-350d64aff801").unwrap());
    assert_string_round_trip(SessionId::parse(&"a".repeat(200)).unwrap());
    assert_string_round_trip(RunId::parse("423a8e7c-fe86-4fa2-afe6-350d64aff801").unwrap());
    assert_string_round_trip(ErrorId::parse("423a8e7c-fe86-4fa2-afe6-350d64aff801").unwrap());
    assert_string_round_trip(ErrorCode::parse("workspace.path_outside_root").unwrap());
    assert_string_round_trip(StageCode::parse("local_models.downloading").unwrap());

    assert!(serde_json::from_str::<SessionId>("\"chat.jsonl\"").is_err());
    assert!(serde_json::from_str::<ErrorCode>("\"Bad\"").is_err());
    assert!(serde_json::from_str::<StageCode>("\"Bad\"").is_err());
}

#[test]
fn deserialization_strips_format_characters() {
    let input = r#"{
        "id": "423a8e7c-fe86-4fa2-afe6-350d64aff801",
        "code": "types.test",
        "params": { "name": "c\u200bd" },
        "external_message": "a\u202eb"
    }"#;
    let error: AppError = serde_json::from_str(input).unwrap();
    assert_eq!(
        error.external_message().map(ExternalMessage::as_str),
        Some("ab")
    );
    assert_eq!(
        error.params().get("name"),
        Some(&ParamValue::Text("cd".to_owned()))
    );
}

#[test]
fn public_types_are_send_sync_static() {
    assert_send_sync::<TaskId>();
    assert_send_sync::<SessionId>();
    assert_send_sync::<RunId>();
    assert_send_sync::<ErrorId>();
    assert_send_sync::<ErrorCode>();
    assert_send_sync::<StageCode>();
    assert_send_sync::<TaskProgress>();
    assert_send_sync::<TaskEvent<String>>();
    assert_send_sync::<ParamValue>();
    assert_send_sync::<ExternalMessage>();
    assert_send_sync::<AppError>();
    assert_send_sync::<AppErrorBuilder>();
    assert_send_sync::<CancellationToken>();
    assert_send_sync::<IdentifierError>();
    assert_send_sync::<CodeError>();
}

#[test]
fn child_token_follows_parent_only() {
    let parent = CancellationToken::new();
    let child = parent.child_token();
    assert!(!parent.is_cancelled());
    assert!(!child.is_cancelled());
    parent.cancel();
    assert!(parent.is_cancelled());
    assert!(child.is_cancelled());

    let parent = CancellationToken::new();
    let child = parent.child_token();
    child.cancel();
    assert!(child.is_cancelled());
    assert!(!parent.is_cancelled());
}

#[test]
fn error_codes_from_downstream_constants_parse() {
    const SAMPLE: ErrorCode = ErrorCode::from_static("types.sample");
    const SAMPLE_STAGE: StageCode = StageCode::from_static("types.sample");
    assert_eq!(ErrorCode::parse(SAMPLE.as_str()).unwrap(), SAMPLE);
    assert_eq!(
        StageCode::parse(SAMPLE_STAGE.as_str()).unwrap(),
        SAMPLE_STAGE
    );
}
