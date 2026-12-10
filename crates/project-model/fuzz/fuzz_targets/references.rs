#![no_main]

use std::slice::from_ref;
use std::str;

use libfuzzer_sys::fuzz_target;
use project_model::syntax::{parse_address, parse_reference, scan_references};

fuzz_target!(|data: &[u8]| {
    let Ok(source) = str::from_utf8(data) else {
        return;
    };
    let range = 0..source.len();
    for reference in scan_references(source, from_ref(&range)) {
        assert_eq!(source.get(reference.span()).unwrap_or(""), reference.text());
        if let Some(error) = reference.error() {
            let span = error.span();
            assert!(span.start <= span.end);
            assert!(span.end <= source.len());
        }
        let canonical = reference.canonical();
        if reference.is_valid() {
            let reparsed = if reference.is_braced() {
                parse_reference(&canonical)
            } else {
                Some(parse_address(&canonical))
            };
            assert!(reparsed.is_some(), "canonical reference must reparse");
            if let Some(reparsed) = reparsed {
                assert!(reparsed.is_valid());
                assert_eq!(reparsed.canonical(), canonical);
            }
            if let Some(address_text) = canonical
                .strip_prefix("@{")
                .and_then(|text| text.strip_suffix('}'))
            {
                let address = parse_address(address_text);
                assert!(address.is_valid());
                assert_eq!(address.canonical(), address_text);
            }
        }
        if let Some(symbol) = reference.symbol() {
            for identifier in symbol.identifiers() {
                if let Ok(rewritten) = identifier.rewrite(source, "renamed") {
                    assert!(rewritten.contains("renamed"));
                    if reference.is_valid() {
                        let start = reference.span().start;
                        let rewritten_reference =
                            scan_references(&rewritten, from_ref(&(0..rewritten.len())))
                                .find(|candidate| candidate.span().start == start);
                        assert!(rewritten_reference.is_some_and(|candidate| candidate.is_valid()));
                    }
                }
            }
        }
    }
    if let Some(reference) = parse_reference(source) {
        let canonical = reference.canonical();
        assert!(!canonical.is_empty() || source.is_empty());
        assert_eq!(source.get(reference.span()).unwrap_or(""), reference.text());
        if reference.is_valid() {
            let reparsed = parse_reference(&canonical);
            assert!(
                reparsed
                    .as_ref()
                    .is_some_and(|reparsed| reparsed.is_valid())
            );
            if let Some(reparsed) = reparsed {
                assert_eq!(reparsed.canonical(), canonical);
            }
        }
    }
    let address = parse_address(source);
    if address.is_valid() {
        let canonical = address.canonical();
        let reparsed = parse_address(&canonical);
        assert!(reparsed.is_valid());
        assert_eq!(reparsed.canonical(), canonical);
    }
});
