pub mod contracts;
pub mod schema;
pub mod syntax;

pub use contracts::{
    Diagnostic, DiagnosticCode, Parsed, RelatedLocation, Severity, SymbolId, TextEdit, is_valid_id,
    parse_id,
};
pub use schema::{
    AliasViolation, DuplicateSearchName, ENTITY_FILE_EXTENSION, Entity, EntityKind,
    GENERATION_NODE_FILE_EXTENSION, GenerationKind, GenerationNode, GenerationParams, IdLocation,
    InputBinding, MarkerTime, MediaBinding, MediaOutput, MediaSourceViolation, NameEntry,
    OUTPUT_MEDIA_FILE_EXTENSION, OUTPUT_RECORD_VERSION, OUTPUT_TEXT_FILE_EXTENSION,
    OutputRecordRef, TextOutput, TimeMarker, TimeMilliseconds, Variant, ascii_short_name,
    check_duplicate_ids, duplicate_search_names, generate_id, is_object_file_name,
    normalize_search_text, output_ownership_conflicts, parse_entity, parse_generation_node,
    parse_media_output, parse_text_output, transliterate, validate_alias_list,
    validate_alias_value, validate_media_output_source, validate_media_source,
};
pub use syntax::{
    Address, ExpectedToken, FrameIndex, Identifier, IdentifierRole, MediaPath, MediaRoot,
    MediaSegment, RatioBasisPoints, Reference, ReferenceDiagnosticCode, ReferenceScanner,
    RewriteError, Selector, SelectorValue, SymbolAddress, SyntaxError, is_identifier,
    parse_address, parse_reference, scan_references,
};