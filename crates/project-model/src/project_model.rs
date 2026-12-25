pub mod assemble_film;
pub mod batch_recipe;
pub mod compiler;
pub mod continuity_ledger;
pub mod contracts;
pub mod creative_lint;
pub mod creative_ops;
pub mod entity_media_edit;
pub mod graph;
pub mod language;
mod manifest;
pub mod schema;
pub mod source_import;
pub mod storyboard;
pub mod syntax;

pub use assemble_film::{
    FILM_DOCUMENT_VERSION, FilmAudioClip, FilmAudioTrack, FilmAudioTracks, FilmClip, FilmDocument,
    FilmMixSettings, FilmTimeline, MissingVideoShot, PersistedClipTrim, order_shot_symbols,
    parse_film_document, serialize_film_document,
};
pub use batch_recipe::{
    batch_recipe_media_paths, compute_batch_recipe_fingerprint, inherited_generation_model,
};
pub use compiler::{
    AudioMode, BoundSlot, CandidateSlot, CompileMode, CompilePlan, CompileResult, Consumer,
    EffectFragment, InputRole, MediaFactCategory, MediaFactEntry, MediaFactError,
    MediaFactRequest, MediaFactResult, MediaFacts, ModelSchema, ParameterEffect, ParameterRule,
    ParameterValueType, PromptPart, ReferenceEffect, ResolvedMedia, ResolvedTarget, SelectorLabel,
    SlotSource, SlotTransform, SourceCategory, TextPromptPolicy, TypedParams, classify_path,
    classify_project_path, compile, compile_for_preview, compile_prompt_for_preview,
    compile_with_mode, parse_source, parse_source_in_scope, reference_effect, resolve, resolve_in_scope, update_snapshot,
};
pub use continuity_ledger::{
    CONTINUITY_LEDGER_PATH, ContinuityAttribute, ContinuityCheckReport, ContinuityCheckVerdict,
    ContinuityEventStatus, ContinuityFinding, ContinuityImpactItem, ContinuityImpactReport,
    ContinuityLedger, ContinuityLedgerError, ContinuityOperation, ContinuityStateEvent,
    EntityContinuityState, ImpactSubject, ImpactTier, InformationGap, MaterializedContinuityView,
    append_continuity_events, compute_impact_of, derive_info_gap_matrix, derive_state_at,
    parse_continuity_ledger, run_continuity_check, script_scene_ids,
};
pub use contracts::*;
pub use creative_lint::{
    CreativeLintCategory, CreativeLintFinding, CreativeLintReport, CreativeLintSeverity,
    PromptLintOptions, StoryboardLintOptions, lint_entity, lint_prompt, lint_prompt_with_scripts,
    lint_script, lint_storyboard,
};
pub use creative_ops::CanvasSelectionPrompt;
pub use graph::{DependencyGraph, NodeState, RunLayers, SkipReason, SkippedNode, plan_run, plan_run_in};
pub use language::{
    CompletionContext, CompletionItem, CompletionMatch, CompletionQuery, FileTextEdits,
    HoverData, RenamePlan, RenameSubject, Repair, RepairAction, SearchForms, SearchMatch,
    SearchMatcher, SearchQuery, code_actions, complete, complete_in_scope, completion_context,
    definition, find_references, hover, plan_reference_repair, plan_reference_repair_in,
    plan_rename, plan_rename_in,
};
pub use manifest::{check_manifest_agent_write, parse_manifest, update_manifest};
pub use schema::{
    AliasViolation, DuplicateSearchName, ENTITY_FILE_EXTENSION, Entity, EntityKind,
    GENERATION_NODE_FILE_EXTENSION, GenerationInputsSlot, GenerationKind, GenerationNode,
    GenerationParams, GenerationRecipeAttribute, GenerationRecipeSource, IdLocation, InputBinding,
    MarkerTime, MediaBinding, MediaOutput, MediaSourceViolation, NameEntry,
    OUTPUT_MEDIA_FILE_EXTENSION, OUTPUT_RECORD_VERSION, OUTPUT_TEXT_FILE_EXTENSION,
    OutputRecordRef, TextOutput, TimeMarker, Variant, VoiceBinding, ascii_short_name,
    check_duplicate_ids, duplicate_search_names, escape_xml_attribute, escape_xml_text,
    generate_id, generate_scoped_id, generation_inputs_slot, is_generation_parameter_name,
    is_object_file_name, normalize_search_text, output_ownership_conflicts, parse_entity,
    parse_generation_node, parse_generation_recipe_source, parse_media_output, parse_text_output,
    transliterate, validate_alias_list, validate_alias_value, validate_media_output_source,
    validate_media_source,
};
pub use entity_media_edit::{
    EntityMediaInsertResult, EntityMediaPlacement, insert_entity_variant_media,
    remove_entity_variant_media, rename_entity_variant_media, reorder_entity_variant_media,
    reorder_entity_variant_media_span,
};
pub use source_import::{
    ImportedSourceChapter, NovelSourceImportPlan, SourceImportError, SourceImportOptions,
    split_novel_to_source_documents,
};
pub use storyboard::{
    ParsedStoryboardRow, ParsedStoryboardTable, StoryboardRow, StoryboardRowJoin,
    parse_storyboard_rows, parse_storyboard_tables, states_match, storyboard_clip_rows,
    storyboard_rows_digest,
};
pub use syntax::{
    Address, ExpectedToken, FrameIndex, Identifier, IdentifierRole, MAX_IDENTIFIER_BYTES,
    MAX_REFERENCE_BYTES, MAX_REFERENCES_PER_SOURCE, MediaPath, MediaRoot, MediaSegment,
    RatioBasisPoints, Reference, ReferenceDiagnosticCode, ReferenceScanner, RewriteError, Selector,
    SelectorValue, SymbolAddress, SyntaxError, TimeMilliseconds, is_identifier, parse_address,
    parse_reference, parse_time_literal, scan_references,
};
