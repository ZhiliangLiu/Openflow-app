pub mod compiler;
pub mod contracts;
pub mod graph;
pub mod language;
mod manifest;
pub mod schema;
pub mod syntax;

pub use compiler::{
    AudioMode, BoundSlot, CandidateSlot, CompilePlan, CompileResult, Consumer, EffectFragment,
    InputRole, MediaFactCategory, MediaFactEntry, MediaFactError, MediaFactRequest,
    MediaFactResult, MediaFacts, ModelSchema, ParameterEffect, ParameterRule, ParameterValueType,
    PromptPart, ReferenceEffect, ResolvedMedia, ResolvedTarget, SelectorLabel, SlotSource,
    SlotTransform, TextPromptPolicy, TypedParams, compile, parse_source, reference_effect, resolve,
    update_snapshot,
};
pub use contracts::*;
pub use graph::{DependencyGraph, Freshness, RunLayers, SkipReason, SkippedNode, plan_run};
pub use language::{
    CompletionItem, CompletionMatch, CompletionQuery, FileTextEdits, HoverData, RenamePlan,
    RenameSubject, Repair, RepairAction, SearchForms, code_actions, complete, definition,
    find_references, hover, plan_reference_repair, plan_rename,
};
pub use manifest::{check_manifest_agent_write, parse_manifest, update_manifest};
pub use schema::{
    AliasViolation, DuplicateSearchName, ENTITY_FILE_EXTENSION, Entity, EntityKind,
    GENERATION_NODE_FILE_EXTENSION, GenerationKind, GenerationNode, GenerationParams,
    GenerationRecipeAttribute, GenerationRecipeSource, IdLocation, InputBinding, MarkerTime,
    MediaBinding, MediaOutput, MediaSourceViolation, NameEntry, OUTPUT_MEDIA_FILE_EXTENSION,
    OUTPUT_RECORD_VERSION, OUTPUT_TEXT_FILE_EXTENSION, OutputRecordRef, TextOutput, TimeMarker,
    Variant, ascii_short_name, check_duplicate_ids, duplicate_search_names, escape_xml_attribute,
    escape_xml_text, generate_id, is_generation_parameter_name, is_object_file_name,
    normalize_search_text, output_ownership_conflicts, parse_entity, parse_generation_node,
    parse_generation_recipe_source, parse_media_output, parse_text_output, transliterate,
    validate_alias_list, validate_alias_value, validate_media_output_source, validate_media_source,
};
pub use syntax::{
    Address, ExpectedToken, FrameIndex, Identifier, IdentifierRole, MAX_IDENTIFIER_BYTES,
    MAX_REFERENCE_BYTES, MAX_REFERENCES_PER_SOURCE, MediaPath, MediaRoot, MediaSegment,
    RatioBasisPoints, Reference, ReferenceDiagnosticCode, ReferenceScanner, RewriteError, Selector,
    SelectorValue, SymbolAddress, SyntaxError, TimeMilliseconds, is_identifier, parse_address,
    parse_reference, parse_time_literal, scan_references,
};
