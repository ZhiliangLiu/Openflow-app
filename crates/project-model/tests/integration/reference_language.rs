use std::collections::BTreeSet;
use std::error::Error;
use std::hint::black_box;
use std::ops::Range;
use std::slice::from_ref;

use project_model::syntax::{
    ExpectedToken, FrameIndex, Identifier, MAX_REFERENCE_BYTES, MAX_REFERENCES_PER_SOURCE,
    MediaPath, RatioBasisPoints, Reference, ReferenceDiagnosticCode, RewriteError, Selector,
    SelectorValue, SymbolAddress, TimeMilliseconds, is_identifier, parse_address, parse_reference,
    scan_references,
};
use serde_json::Value;

const EXAMPLES: &str = include_str!("../reference_examples.json");

fn load_examples() -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(EXAMPLES)?)
}

fn get<'value>(value: &'value Value, key: &str) -> Result<&'value Value, Box<dyn Error>> {
    value
        .get(key)
        .ok_or_else(|| format!("missing key {key}").into())
}

fn get_number(value: &Value, key: &str) -> Result<usize, Box<dyn Error>> {
    let number = get(value, key)?
        .as_u64()
        .ok_or_else(|| format!("{key} is not an unsigned integer"))?;
    Ok(usize::try_from(number)?)
}

fn get_optional_number(value: &Value, key: &str) -> Result<Option<usize>, Box<dyn Error>> {
    match value.get(key) {
        Some(number) => {
            let number = number
                .as_u64()
                .ok_or_else(|| format!("{key} is not an unsigned integer"))?;
            Ok(Some(usize::try_from(number)?))
        }
        None => Ok(None),
    }
}

fn get_text<'value>(value: &'value Value, key: &str) -> Result<&'value str, Box<dyn Error>> {
    get(value, key)?
        .as_str()
        .ok_or_else(|| format!("{key} is not a string").into())
}

fn get_bool(value: &Value, key: &str) -> Result<bool, Box<dyn Error>> {
    get(value, key)?
        .as_bool()
        .ok_or_else(|| format!("{key} is not a boolean").into())
}

fn range_from(value: &Value) -> Result<Range<usize>, Box<dyn Error>> {
    let array = value.as_array().ok_or("range is not an array")?;
    let [start, end] = array.as_slice() else {
        return Err("range does not have two entries".into());
    };
    let start = start.as_u64().ok_or("range start is not an integer")?;
    let end = end.as_u64().ok_or("range end is not an integer")?;
    Ok(usize::try_from(start)?..usize::try_from(end)?)
}

fn get_range(value: &Value, key: &str) -> Result<Range<usize>, Box<dyn Error>> {
    range_from(get(value, key)?)
}

fn get_optional_range(value: &Value, key: &str) -> Result<Option<Range<usize>>, Box<dyn Error>> {
    match value.get(key) {
        Some(range) => Ok(Some(range_from(range)?)),
        None => Ok(None),
    }
}

fn string_list<'value>(
    value: &'value Value,
    key: &str,
) -> Result<Vec<&'value str>, Box<dyn Error>> {
    let array = get(value, key)?
        .as_array()
        .ok_or_else(|| format!("{key} is not an array"))?;
    array
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .ok_or_else(|| "list entry is not a string".into())
        })
        .collect()
}

fn ranges(value: &Value, key: &str) -> Result<Vec<Range<usize>>, Box<dyn Error>> {
    let array = get(value, key)?
        .as_array()
        .ok_or_else(|| format!("{key} is not an array"))?;
    array.iter().map(range_from).collect()
}

fn expected_token(name: &str) -> Result<ExpectedToken, Box<dyn Error>> {
    Ok(match name {
        "address" => ExpectedToken::Address,
        "identifier" => ExpectedToken::Identifier,
        "media_root" => ExpectedToken::MediaRoot,
        "media_segment" => ExpectedToken::MediaSegment,
        "escape_hex_digit" => ExpectedToken::EscapeHexDigit,
        "member_separator_or_selector_or_closing_brace" => {
            ExpectedToken::MemberSeparatorOrSelectorOrClosingBrace
        }
        "selector_or_closing_brace" => ExpectedToken::SelectorOrClosingBrace,
        "path_separator_or_selector_or_closing_brace" => {
            ExpectedToken::PathSeparatorOrSelectorOrClosingBrace
        }
        "selector_name" => ExpectedToken::SelectorName,
        "selector_argument" => ExpectedToken::SelectorArgument,
        "time_unit" => ExpectedToken::TimeUnit,
        "closing_brace" => ExpectedToken::ClosingBrace,
        other => return Err(format!("unknown expected token {other}").into()),
    })
}

fn assert_span(range: &Range<usize>, source: &str) {
    assert!(range.start <= range.end, "inverted range {range:?}");
    assert!(range.end <= source.len(), "range {range:?} exceeds source");
    assert!(
        source.is_char_boundary(range.start),
        "range start {} is not a char boundary",
        range.start
    );
    assert!(
        source.is_char_boundary(range.end),
        "range end {} is not a char boundary",
        range.end
    );
}

fn check_integrity(source: &str, reference: &Reference<'_>) {
    assert_span(&reference.span(), source);
    assert_eq!(
        reference.text(),
        source.get(reference.span()).unwrap_or(""),
        "reference text does not match its span"
    );
    if let Some(error) = reference.error() {
        assert_span(&error.span(), source);
    }
    if let Some(symbol) = reference.symbol() {
        check_symbol_integrity(source, symbol);
    }
    if let Some(media) = reference.media() {
        check_media_integrity(source, media);
    }
    if let Some(selector) = reference.selector() {
        assert_span(&selector.keyword_span(), source);
        if let Some(argument) = selector.argument_span() {
            assert_span(&argument, source);
        }
        assert_span(&selector.span(), source);
    }
}

fn check_symbol_integrity(source: &str, symbol: &SymbolAddress<'_>) {
    let mut previous_end = 0;
    for identifier in symbol.identifiers() {
        check_identifier_integrity(source, identifier);
        assert!(identifier.span().start >= previous_end);
        previous_end = identifier.span().end;
    }
}

fn check_identifier_integrity(source: &str, identifier: &Identifier<'_>) {
    assert_span(&identifier.span(), source);
    assert_eq!(
        identifier.text(),
        source.get(identifier.span()).unwrap_or(""),
        "identifier text does not match its span"
    );
    let bytes = identifier.text().as_bytes();
    assert!(bytes.first().is_some_and(|byte| byte.is_ascii_lowercase()));
    assert!(bytes.iter().skip(1).all(|byte| byte.is_ascii_lowercase()
        || byte.is_ascii_digit()
        || *byte == b'_'
        || *byte == b'-'));
}

fn check_media_integrity(source: &str, media: &MediaPath<'_>) {
    assert_span(&media.span(), source);
    assert_span(&media.path_span(), source);
    assert_span(&media.root_span(), source);
    assert_eq!(
        media.raw_path(),
        source.get(media.path_span()).unwrap_or("")
    );
    for segment in media.segments() {
        assert_span(&segment.span(), source);
        assert_eq!(segment.raw(), source.get(segment.span()).unwrap_or(""));
    }
}

fn check_diagnostic(reference: &Reference<'_>, expected: &Value) -> Result<(), Box<dyn Error>> {
    let error = reference
        .error()
        .ok_or("expected a syntax diagnostic but the reference parsed cleanly")?;
    let code = get_text(expected, "code")?;
    assert_eq!(error.code().code(), code);
    assert_eq!(error.span(), get_range(expected, "span")?);
    if expected.get("expected").is_some() {
        assert_eq!(
            error.expected(),
            Some(expected_token(get_text(expected, "expected")?)?)
        );
    }
    Ok(())
}

fn check_optional_diagnostic(
    reference: &Reference<'_>,
    case: &Value,
) -> Result<(), Box<dyn Error>> {
    match case.get("diagnostic") {
        Some(expected) => check_diagnostic(reference, expected),
        None => {
            assert!(
                reference.error().is_none(),
                "unexpected diagnostic {:?}",
                reference.error()
            );
            Ok(())
        }
    }
}

fn check_selector(selector: &Selector<'_>, expected: &Value) -> Result<(), Box<dyn Error>> {
    let form = get_text(expected, "form")?;
    let value = get_optional_number(expected, "value")?;
    let actual = match form {
        "name" => SelectorValue::Name,
        "summary" => SelectorValue::Summary,
        "desc" => SelectorValue::Desc,
        "anchor" => SelectorValue::Anchor,
        "image" => SelectorValue::Image,
        "output" => SelectorValue::Output,
        "first" => SelectorValue::First,
        "last" => SelectorValue::Last,
        "time" => SelectorValue::Time(TimeMilliseconds::new(u64::try_from(
            value.ok_or("time selector needs a value")?,
        )?)),
        "frame" => SelectorValue::Frame(FrameIndex::new(u64::try_from(
            value.ok_or("frame selector needs a value")?,
        )?)),
        "ratio" => SelectorValue::Ratio(RatioBasisPoints::new(u64::try_from(
            value.ok_or("ratio selector needs a value")?,
        )?)),
        "unknown" => SelectorValue::Unknown,
        other => return Err(format!("unknown selector form {other}").into()),
    };
    assert_eq!(selector.value(), actual);
    assert_eq!(
        selector.keyword_span(),
        get_range(expected, "keyword_span")?
    );
    assert_eq!(
        selector.argument_span(),
        get_optional_range(expected, "argument_span")?
    );
    Ok(())
}

fn check_media(media: &MediaPath<'_>, expected: &Value) -> Result<(), Box<dyn Error>> {
    let root = get_text(expected, "root")?;
    assert_eq!(media.root().as_str(), root);
    assert_eq!(media.raw_path(), get_text(expected, "raw_path")?);
    assert_eq!(media.path_span(), get_range(expected, "path_span")?);
    assert_eq!(media.decoded_path(), get_text(expected, "decoded_path")?);
    assert_eq!(
        string_list(expected, "raw_segments")?,
        media
            .segments()
            .iter()
            .map(|segment| segment.raw())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        string_list(expected, "decoded_segments")?,
        media
            .segments()
            .iter()
            .map(|segment| segment.decoded())
            .collect::<Vec<_>>()
    );
    Ok(())
}

fn check_case(source: &str, reference: &Reference<'_>, case: &Value) -> Result<(), Box<dyn Error>> {
    assert_eq!(reference.span(), get_range(case, "span")?);
    let valid = get_bool(case, "valid")?;
    assert_eq!(reference.is_valid(), valid);
    if !valid {
        assert!(
            reference.error().is_some(),
            "invalid case has no diagnostic"
        );
    }
    assert_eq!(reference.canonical(), get_text(case, "canonical")?);
    if let Some(root) = case.get("root") {
        let symbol = reference.symbol().ok_or("expected a symbolic address")?;
        assert_eq!(
            symbol.root().text(),
            root.as_str().ok_or("root is not a string")?
        );
        let expected_members = string_list(case, "members")?;
        let members: Vec<&str> = symbol
            .members()
            .iter()
            .map(|member| member.text())
            .collect();
        assert_eq!(members, expected_members);
    } else {
        assert!(reference.symbol().is_none());
    }
    if let Some(expected) = case.get("media") {
        check_media(
            reference.media().ok_or("expected a media address")?,
            expected,
        )?;
    }
    match case.get("selector") {
        Some(expected) => {
            check_selector(reference.selector().ok_or("expected a selector")?, expected)?
        }
        None => assert!(reference.selector().is_none()),
    }
    check_optional_diagnostic(reference, case)?;
    check_integrity(source, reference);
    if reference.is_valid() {
        let canonical = reference.canonical();
        let reparsed = if reference.is_braced() {
            parse_reference(&canonical).ok_or("canonical reference does not reparse")?
        } else {
            parse_address(&canonical)
        };
        assert!(reparsed.is_valid());
        assert_eq!(reparsed.canonical(), canonical);
    }
    Ok(())
}

fn reference_cases(examples: &Value) -> Result<&[Value], Box<dyn Error>> {
    examples
        .get("references")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| "reference cases are missing".into())
}

#[test]
fn reference_examples_parse() -> Result<(), Box<dyn Error>> {
    let examples = load_examples()?;
    for case in reference_cases(&examples)? {
        let input = get_text(case, "input")?;
        let name = get_text(case, "name")?;
        let reference =
            parse_reference(input).ok_or_else(|| format!("{name} did not start a reference"))?;
        assert!(reference.is_braced());
        check_case(input, &reference, case)
            .map_err(|error| format!("{}: {error}", get_text(case, "name").unwrap_or("unknown")))?;
    }
    Ok(())
}

#[test]
fn address_examples_parse() -> Result<(), Box<dyn Error>> {
    let examples = load_examples()?;
    let cases = examples
        .get("addresses")
        .and_then(Value::as_array)
        .ok_or("address cases are missing")?;
    for case in cases {
        let input = get_text(case, "input")?;
        let address = parse_address(input);
        assert!(!address.is_braced());
        assert_eq!(address.span(), 0..input.len());
        check_case(input, &address, case)
            .map_err(|error| format!("{}: {error}", get_text(case, "name").unwrap_or("unknown")))?;
    }
    Ok(())
}

#[test]
fn scan_examples_match() -> Result<(), Box<dyn Error>> {
    let examples = load_examples()?;
    let cases = examples
        .get("scans")
        .and_then(Value::as_array)
        .ok_or("scan cases are missing")?;
    for case in cases {
        let source = get_text(case, "source")?;
        let expected = get(case, "references")?
            .as_array()
            .ok_or("scan references are not an array")?;
        let scanned: Vec<Reference<'_>> =
            scan_references(source, &ranges(case, "ranges")?).collect();
        assert_eq!(scanned.len(), expected.len(), "{}", get_text(case, "name")?);
        for (reference, expected) in scanned.iter().zip(expected) {
            assert_eq!(reference.span(), get_range(expected, "span")?);
            assert_eq!(reference.is_valid(), get_bool(expected, "valid")?);
            assert_eq!(reference.canonical(), get_text(expected, "canonical")?);
            check_optional_diagnostic(reference, expected)?;
            check_integrity(source, reference);
        }
    }
    Ok(())
}

fn identifier_for<'source>(
    symbol: &'source SymbolAddress<'source>,
    case: &Value,
) -> Result<&'source Identifier<'source>, Box<dyn Error>> {
    match get_text(case, "role")? {
        "root" => Ok(symbol.root()),
        "member" => {
            let index = get_number(case, "member_index")?;
            symbol
                .members()
                .get(index)
                .ok_or_else(|| format!("member {index} is missing").into())
        }
        other => Err(format!("unknown identifier role {other}").into()),
    }
}

#[test]
fn rename_examples_rewrite_identifiers() -> Result<(), Box<dyn Error>> {
    let examples = load_examples()?;
    let cases = examples
        .get("rewrites")
        .and_then(Value::as_array)
        .ok_or("rewrite cases are missing")?;
    for case in cases {
        let input = get_text(case, "input")?;
        let reference = parse_reference(input).ok_or("rewrite input is not a reference")?;
        let symbol = reference.symbol().ok_or("rewrite input is not symbolic")?;
        let identifier = identifier_for(symbol, case)?;
        let replacement = get_text(case, "replacement")?;
        let current_source = match case.get("current_source") {
            Some(value) => value.as_str().ok_or("current_source is not a string")?,
            None => input,
        };
        match case.get("failure") {
            Some(failure) => {
                let failure = failure.as_str().ok_or("failure is not a string")?;
                let error = identifier
                    .rewrite(current_source, replacement)
                    .err()
                    .ok_or("rewrite unexpectedly succeeded")?;
                match failure {
                    "invalid_replacement" => assert_eq!(error, RewriteError::InvalidReplacement),
                    "source_changed" => assert_eq!(error, RewriteError::SourceChanged),
                    other => return Err(format!("unknown rewrite failure {other}").into()),
                }
            }
            None => {
                let rewritten = identifier.rewrite(current_source, replacement)?;
                assert_eq!(rewritten, get_text(case, "rewritten")?);
                assert!(parse_reference(&rewritten).is_some_and(|reference| reference.is_valid()));
            }
        }
    }
    Ok(())
}

#[test]
fn plain_text_is_not_a_reference() {
    assert!(parse_reference("").is_none());
    assert!(parse_reference("@").is_none());
    assert!(parse_reference("{a}").is_none());
    assert!(parse_reference(" @{a}").is_none());
    assert!(parse_reference("text @{a}").is_none());
}

#[test]
fn reference_at_the_byte_limit_is_too_long() -> Result<(), Box<dyn Error>> {
    let mut source = String::from("@{");
    source.push_str("a".repeat(1022).as_str());
    assert_eq!(source.len(), 1024);
    let reference = parse_reference(&source).ok_or("limit input is a reference")?;
    assert_eq!(
        reference.error().map(|error| error.code()),
        Some(ReferenceDiagnosticCode::TooLong)
    );
    assert_eq!(reference.span(), 0..1024);
    assert_eq!(reference.error().map(|error| error.span()), Some(0..1024));

    let mut multibyte = String::from("@{");
    multibyte.push_str("中".repeat(400).as_str());
    let reference = parse_reference(&multibyte).ok_or("limit input is a reference")?;
    let error = reference.error().ok_or("multibyte input is too long")?;
    assert_eq!(error.code(), ReferenceDiagnosticCode::TooLong);
    assert_eq!(error.span().end, 1022);
    assert!(multibyte.is_char_boundary(error.span().end));
    Ok(())
}

#[test]
fn reference_limit_counts_bytes_not_chars() -> Result<(), Box<dyn Error>> {
    let mut source = "@{".to_owned();
    source.push_str("中".repeat(341).as_str());
    assert!(source.len() > 1024);
    let reference = parse_reference(&source).ok_or("input starts a reference")?;
    assert_eq!(
        reference.error().map(|error| error.code()),
        Some(ReferenceDiagnosticCode::TooLong)
    );
    Ok(())
}

#[test]
fn reference_may_fill_the_byte_limit() -> Result<(), Box<dyn Error>> {
    let mut source = String::from("@{media:imports");
    for _ in 0..504 {
        source.push_str("/a");
    }
    source.push('}');
    assert_eq!(source.len(), MAX_REFERENCE_BYTES);
    let reference = parse_reference(&source).ok_or("limit input is a reference")?;
    assert!(reference.is_valid());
    assert_eq!(reference.span(), 0..MAX_REFERENCE_BYTES);
    Ok(())
}

#[test]
fn scanner_yields_at_most_the_source_limit() {
    let mut source = String::new();
    for _ in 0..4200 {
        source.push_str("@{a}");
    }
    let full_range = 0..source.len();
    let scanned: Vec<Reference<'_>> = scan_references(&source, from_ref(&full_range)).collect();
    assert_eq!(scanned.len(), MAX_REFERENCES_PER_SOURCE);
    assert_eq!(scanned.first().map(Reference::span), Some(0..4));
    assert_eq!(scanned.last().map(Reference::span), Some(16380..16384));
}

#[test]
fn scanner_uses_only_the_given_ranges() {
    let source = "aa @{a} bb @{b} cc @{c}";
    let scanned: Vec<Reference<'_>> = scan_references(source, &[0..8, 15..24]).collect();
    let spans: Vec<Range<usize>> = scanned.iter().map(Reference::span).collect();
    assert_eq!(spans, vec![3..7, 19..23]);
}

#[test]
fn scanner_tolerates_ranges_inside_multibyte_characters() {
    let source = "\u{4e2d} @{a} \u{6587}";
    let split_range = 1..11;
    let scanned: Vec<Reference<'_>> = scan_references(source, from_ref(&split_range)).collect();
    assert_eq!(scanned.first().map(Reference::span), Some(4..8));
}

#[test]
fn scanner_handles_overlapping_ranges_without_duplicates() {
    let source = "@{a} @{b}";
    let scanned: Vec<Reference<'_>> =
        scan_references(source, &[0..source.len(), 4..source.len()]).collect();
    let spans: Vec<Range<usize>> = scanned.iter().map(Reference::span).collect();
    assert_eq!(spans, vec![0..4, 5..9]);
}

#[test]
fn scanner_extends_a_reference_across_overlapping_ranges() {
    let source = "xx@{a}";
    let scanned: Vec<Reference<'_>> = scan_references(source, &[0..3, 2..6]).collect();
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned.first().map(Reference::span), Some(2..6));
    assert!(scanned.first().is_some_and(Reference::is_valid));
}

#[test]
fn diagnostic_codes_are_namespaced_and_unique() {
    let codes = [
        ReferenceDiagnosticCode::Unclosed,
        ReferenceDiagnosticCode::TooLong,
        ReferenceDiagnosticCode::InvalidIdentifier,
        ReferenceDiagnosticCode::UnexpectedToken,
        ReferenceDiagnosticCode::InvalidPathEscape,
        ReferenceDiagnosticCode::InvalidPath,
        ReferenceDiagnosticCode::UnknownSelector,
        ReferenceDiagnosticCode::InvalidArgument,
        ReferenceDiagnosticCode::NumericOverflow,
        ReferenceDiagnosticCode::RootMissing,
        ReferenceDiagnosticCode::RootAmbiguous,
        ReferenceDiagnosticCode::ScopeViolation,
        ReferenceDiagnosticCode::Shadowed,
        ReferenceDiagnosticCode::MemberMissing,
        ReferenceDiagnosticCode::SelectorForbidden,
        ReferenceDiagnosticCode::MediaMissing,
        ReferenceDiagnosticCode::SelectorOutOfBounds,
        ReferenceDiagnosticCode::ContextForbidden,
        ReferenceDiagnosticCode::SlotUnavailable,
    ];
    let mut unique = BTreeSet::new();
    for code in codes {
        let stable = code.code();
        assert!(stable.starts_with("project_model.ref."), "{stable}");
        assert!(unique.insert(stable), "duplicate code {stable}");
    }
    assert_eq!(unique.len(), codes.len());
}

#[test]
fn identifiers_follow_the_lexical_rule() {
    assert!(is_identifier("a"));
    assert!(is_identifier("linxiao"));
    assert!(is_identifier("shot01"));
    assert!(is_identifier("a-b_c9"));
    assert!(is_identifier("a".repeat(64).as_str()));
    assert!(!is_identifier(""));
    assert!(!is_identifier("A"));
    assert!(!is_identifier("1a"));
    assert!(!is_identifier("-a"));
    assert!(!is_identifier("_a"));
    assert!(!is_identifier("a b"));
    assert!(!is_identifier("a/b"));
    assert!(!is_identifier("a#b"));
    assert!(!is_identifier("a".repeat(65).as_str()));
    assert!(!is_identifier("linxiao中"));
}

#[test]
fn malformed_input_never_panics_or_escapes_its_span() {
    let seeds = [
        "",
        "@",
        "@{",
        "@{}",
        "@{a",
        "@{a}",
        "@{a/b/c}",
        "@{a/b/c/d}",
        "@{media:",
        "@{media:imports/",
        "@{media:imports/a%",
        "@{x#",
        "@{x#t=",
        "@{x#at=",
        "@{x#f=",
        "@{x#foo}",
        "@{x#at=1.01}",
        "@{x&y}",
        "@{a}\\@{b}",
        "中文@{英雄}🙂",
        "@{a}\n@{b}",
        "@{media:imports/%E4%B8%AD.png}",
        "@{media:imports/a%.png}",
        "@{a#t=1:2:3}",
        "@{a#t=:}",
        "@{a#at=...}",
        "@{a#f=--}",
        "@{a/b/c#t=1.2.3s}",
    ];
    let insertions = ["{", "}", "@", "/", "#", "%", "&", ":", "\n", "中", "🙂"];
    for seed in seeds {
        check_scanned_text(seed);
        let characters: Vec<char> = seed.chars().collect();
        for index in 0..=characters.len() {
            let mut inserted = String::new();
            for (position, character) in characters.iter().enumerate() {
                if position == index {
                    for insertion in insertions {
                        inserted.push_str(insertion);
                    }
                }
                inserted.push(*character);
            }
            if index == characters.len() {
                for insertion in insertions {
                    inserted.push_str(insertion);
                }
            }
            check_scanned_text(&inserted);
            let truncated: String = characters.iter().take(index).collect();
            check_scanned_text(&truncated);
            check_scanned_text(&inserted.chars().rev().collect::<String>());
        }
    }
}

fn check_scanned_text(source: &str) {
    let mut previous_end = 0;
    let full_range = 0..source.len();
    for reference in scan_references(source, from_ref(&full_range)) {
        let span = reference.span();
        assert!(span.start >= previous_end, "scanner overlap in {source:?}");
        assert!(span.start < span.end, "scanner stalled in {source:?}");
        previous_end = span.end;
        check_integrity(source, &reference);
        black_box(reference.canonical());
    }
    for start in 0..=source.len() {
        if !source.is_char_boundary(start) {
            continue;
        }
        let suffix = &source[start..];
        if let Some(reference) = parse_reference(suffix) {
            check_integrity(suffix, &reference);
        }
        let address = parse_address(suffix);
        check_integrity(suffix, &address);
    }
}
