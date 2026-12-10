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
        let canonical = reference.canonical();
        let reparsed = if reference.is_braced() {
            parse_reference(&canonical)
        } else {
            Some(parse_address(&canonical))
        };
        if let Some(reparsed) = reparsed
            && reference.is_valid()
        {
            assert!(reparsed.is_valid());
            assert_eq!(reparsed.canonical(), canonical);
        }
        if let Some(symbol) = reference.symbol() {
            for identifier in symbol.identifiers() {
                if let Ok(rewritten) = identifier.rewrite(source, "renamed") {
                    assert!(rewritten.contains("renamed"));
                }
            }
        }
    }
    if let Some(reference) = parse_reference(source) {
        let canonical = reference.canonical();
        assert!(!canonical.is_empty() || source.is_empty());
    }
    let address = parse_address(source);
    if address.is_valid() {
        let canonical = address.canonical();
        let reparsed = parse_address(&canonical);
        assert!(reparsed.is_valid());
        assert_eq!(reparsed.canonical(), canonical);
    }
});
