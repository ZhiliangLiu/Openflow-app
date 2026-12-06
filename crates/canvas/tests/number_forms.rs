use canvas::{CanvasCommand, CanvasDocument, CanvasError, CanvasSession, NodeId};
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("fixtures/number-forms.json");

const JAVASCRIPT_ABOVE_TWO_POW53: &str = "9007199254740992";
const JAVASCRIPT_U64_MAX: &str = "18446744073709552000";
const JAVASCRIPT_BEYOND_U64: &str = "18446744073709552000";
const JAVASCRIPT_HUGE_INTEGER: &str = "1.2345678901234568e+29";
const JAVASCRIPT_DECIMAL: &str = "0.1";
const JAVASCRIPT_MAX_DOUBLE: &str = "1.7976931348623157e+308";
const JAVASCRIPT_LONG_DECIMAL: &str = "0.30000000000000004";
const JAVASCRIPT_TINY_NORMAL: &str = "2.225073858507201e-308";
const JAVASCRIPT_EXPONENT_INTEGER: &str = "100";
const JAVASCRIPT_EXPONENT_DECIMAL: &str = "0.0025";
const JAVASCRIPT_UNDERFLOW: &str = "0";

fn javascript(text: &str) -> f64 {
    text.parse().unwrap()
}

fn document() -> CanvasDocument {
    CanvasDocument::parse(FIXTURE).unwrap()
}

fn edited_output() -> String {
    let mut session = CanvasSession::open(document());
    session
        .apply(CanvasCommand::RenameNodes {
            renames: vec![(
                NodeId::parse("number-forms").unwrap(),
                "number forms renamed".to_owned(),
            )],
        })
        .unwrap();
    String::from_utf8(session.document().to_bytes().unwrap()).unwrap()
}

#[test]
fn integers_within_u64_stay_integers() {
    let output = edited_output();
    let value: Value = serde_json::from_str(&output).unwrap();
    let data = &value["nodes"][0]["data"];
    assert_eq!(data["aboveTwoPow53"].as_u64(), Some(9_007_199_254_740_993));
    assert_eq!(data["u64Max"].as_u64(), Some(u64::MAX));
    assert_eq!(
        data["aboveTwoPow53"].as_u64().unwrap() as f64,
        javascript(JAVASCRIPT_ABOVE_TWO_POW53)
    );
    assert_eq!(
        data["u64Max"].as_u64().unwrap() as f64,
        javascript(JAVASCRIPT_U64_MAX)
    );
    assert!(output.contains(r#""aboveTwoPow53":9007199254740993"#));
    assert!(output.contains(r#""u64Max":18446744073709551615"#));
}

#[test]
fn integers_beyond_u64_round_like_javascript() {
    let output = edited_output();
    let value: Value = serde_json::from_str(&output).unwrap();
    let data = &value["nodes"][0]["data"];
    assert_eq!(
        data["beyondU64"].as_f64(),
        Some(javascript(JAVASCRIPT_BEYOND_U64))
    );
    assert_eq!(
        data["hugeInteger"].as_f64(),
        Some(javascript(JAVASCRIPT_HUGE_INTEGER))
    );
    assert!(output.contains(r#""beyondU64":1.8446744073709552e+19"#));
    assert!(output.contains(r#""hugeInteger":1.2345678901234568e+29"#));
}

#[test]
fn decimals_round_trip_like_javascript() {
    let output = edited_output();
    let value: Value = serde_json::from_str(&output).unwrap();
    let data = &value["nodes"][0]["data"];
    assert_eq!(
        data["decimal"].as_f64(),
        Some(javascript(JAVASCRIPT_DECIMAL))
    );
    assert_eq!(
        data["maxDouble"].as_f64(),
        Some(javascript(JAVASCRIPT_MAX_DOUBLE))
    );
    assert_eq!(
        data["longDecimal"].as_f64(),
        Some(javascript(JAVASCRIPT_LONG_DECIMAL))
    );
    assert_eq!(
        data["tinyNormal"].as_f64(),
        Some(javascript(JAVASCRIPT_TINY_NORMAL))
    );
    assert_eq!(
        data["exponentInteger"].as_f64(),
        Some(javascript(JAVASCRIPT_EXPONENT_INTEGER))
    );
    assert_eq!(
        data["exponentDecimal"].as_f64(),
        Some(javascript(JAVASCRIPT_EXPONENT_DECIMAL))
    );
    assert!(output.contains(r#""decimal":0.1"#));
    assert!(output.contains(r#""maxDouble":1.7976931348623157e+308"#));
    assert!(output.contains(r#""longDecimal":0.30000000000000004"#));
    assert!(output.contains(r#""tinyNormal":2.225073858507201e-308"#));
    assert!(output.contains(r#""exponentInteger":100.0"#));
    assert!(output.contains(r#""exponentDecimal":0.0025"#));
}

#[test]
fn negative_zero_is_written_as_negative_zero() {
    let output = edited_output();
    let value: Value = serde_json::from_str(&output).unwrap();
    let data = &value["nodes"][0]["data"];
    assert!(data["negativeZero"].as_f64().unwrap().is_sign_negative());
    assert!(
        data["negativeZeroDecimal"]
            .as_f64()
            .unwrap()
            .is_sign_negative()
    );
    assert!(output.contains(r#""negativeZero":-0.0"#));
    assert!(output.contains(r#""negativeZeroDecimal":-0.0"#));
}

#[test]
fn underflow_becomes_zero() {
    let output = edited_output();
    let value: Value = serde_json::from_str(&output).unwrap();
    let underflow = value["nodes"][0]["data"]["underflow"].as_f64().unwrap();
    assert_eq!(underflow, javascript(JAVASCRIPT_UNDERFLOW));
    assert!(!underflow.is_sign_negative());
    assert!(output.contains(r#""underflow":0.0"#));
}

#[test]
fn overflow_literal_fails_to_open() {
    let bytes = br#"{"openflowCanvas":true,"nodes":[{"id":"overflow","data":{"value":1e400}}],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#;
    assert!(matches!(
        CanvasDocument::parse(bytes),
        Err(CanvasError::Json(_))
    ));
}

#[test]
fn unedited_document_returns_original_bytes_with_odd_numbers() {
    let document = document();
    assert_eq!(document.to_bytes().unwrap(), FIXTURE);
}
