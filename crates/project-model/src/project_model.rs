pub mod audio_first;
pub mod compiler;
pub mod contracts;
pub mod creative_ops;
pub mod entity_media_edit;
pub mod graph;
pub mod language;
mod manifest;
pub mod recipe;
pub mod rough_cut;
pub mod schema;
pub mod staleness;
pub mod syntax;
pub mod triage;

pub use audio_first::{
    DialogueLine, ShotDurationEstimate, TimedCaption, VoiceBinding, estimate_line_speech_ms,
    estimate_shot_durations, extract_dialogue_lines, format_srt,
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
pub use contracts::*;
pub use creative_ops::{
    BudgetPolicy, BudgetStatus, CanvasSelectionPrompt, ContactSheetEntry, ContinuityCheck,
    ContinuityIssue, ContinuityIssueKind, ContinuityProbeMetrics, ContinuityReport,
    ContinuityThresholds, EntityContactSheet, ProjectBudgetLedger, SpendCategory, SpendEntry,
    build_entity_contact_sheet, evaluate_continuity,
};
pub use graph::{DependencyGraph, Freshness, RunLayers, SkipReason, SkippedNode, plan_run, plan_run_in};
pub use language::{
    CompletionContext, CompletionItem, CompletionMatch, CompletionQuery, FileTextEdits,
    HoverData, RenamePlan, RenameSubject, Repair, RepairAction, SearchForms, SearchMatch,
    SearchMatcher, SearchQuery, code_actions, complete, complete_in_scope, completion_context,
    definition, find_references, hover, plan_reference_repair, plan_reference_repair_in,
    plan_rename, plan_rename_in,
};
pub use manifest::{check_manifest_agent_write, parse_manifest, update_manifest};
pub use recipe::{
    DocumentShotAnchor, IncrementalScriptCanvasIndex, InstantiatedNodeDraft, InstantiatedSubgraph,
    RecipeEdgeTemplate, RecipeNodeTemplate, RecipeParamKind, RecipeParamSpec,
    ScriptCanvasLinkIndex, SubgraphRecipe, plan_reverse_script_link,
};
pub use rough_cut::{
    CutPointPair, RoughCutShot, RoughCutTimeline, ShotMediaOverlay, ShotSourceKind,
    export_capcut_draft_json, export_fcpxml, export_otio_json,
};
pub use schema::{
    AliasViolation, DuplicateSearchName, ENTITY_FILE_EXTENSION, Entity, EntityKind,
    GENERATION_NODE_FILE_EXTENSION, GenerationInputsSlot, GenerationKind, GenerationNode,
    GenerationParams, GenerationRecipeAttribute, GenerationRecipeSource, IdLocation, InputBinding,
    MarkerTime, MediaBinding, MediaOutput, MediaSourceViolation, NameEntry,
    OUTPUT_MEDIA_FILE_EXTENSION, OUTPUT_RECORD_VERSION, OUTPUT_TEXT_FILE_EXTENSION,
    OutputRecordRef, TextOutput, TimeMarker, Variant, ascii_short_name, check_duplicate_ids,
    duplicate_search_names, escape_xml_attribute, escape_xml_text, generate_id,
    generate_scoped_id, generation_inputs_slot, is_generation_parameter_name, is_object_file_name,
    normalize_search_text, output_ownership_conflicts, parse_entity, parse_generation_node,
    parse_generation_recipe_source, parse_media_output, parse_text_output, transliterate,
    validate_alias_list, validate_alias_value, validate_media_output_source, validate_media_source,
};
pub use entity_media_edit::{
    EntityMediaInsertResult, EntityMediaPlacement, insert_entity_variant_media,
    remove_entity_variant_media, rename_entity_variant_media, reorder_entity_variant_media,
    reorder_entity_variant_media_span,
};
pub use staleness::{
    AdoptedDigestRecord, CascadeImpactSummary, ConsumedFieldKind, ConsumedReferenceDigest,
    StalenessCause, StalenessExplanation, content_digest_hex, explain_staleness,
    summarize_cascade_impact,
};
pub use syntax::{
    Address, ExpectedToken, FrameIndex, Identifier, IdentifierRole, MAX_IDENTIFIER_BYTES,
    MAX_REFERENCE_BYTES, MAX_REFERENCES_PER_SOURCE, MediaPath, MediaRoot, MediaSegment,
    RatioBasisPoints, Reference, ReferenceDiagnosticCode, ReferenceScanner, RewriteError, Selector,
    SelectorValue, SymbolAddress, SyntaxError, TimeMilliseconds, is_identifier, parse_address,
    parse_reference, parse_time_literal, scan_references,
};
pub use triage::{
    AnnotationCategory, LightboxTake, MAX_MATRIX_CELLS, MatrixAxis, MatrixCell, MatrixModelOption,
    MatrixShootPlan, MatrixShootSpec, NormalizedRect, TakeAnnotation, TakeDecision,
    TakeLightboxSession, TriageCommand, build_patch_prompt_hint,
};
