# Voice binding has no voice source or catalog

Module: ui

## Background

The Creative Studio drawers **Entity Visual Bible** and **Audio-First Timing & SRT** document a default voice binding for character entities (`studio.contact_sheet.bind_voice`). The project model already stores and serializes `VoiceBinding { provider, voice_id, reference_audio, speech_rate, pitch_semitones, emotion_default }` on an entity (`crates/project-model/src/audio_first.rs`), and `AppHandle::bind_entity_voice` writes it atomically to the entity XML (`crates/app/src/creative_workflow.rs`).

## Current gap

- No provider, plugin or settings surface exposes a list of TTS voices or voice catalogs. Media providers only expose generation models and generic audio/TTS parameters; there is no lookup from a character entity to selectable voice IDs.
- The previous UI fabricated `provider: "default"` and `voice_id: "voice_<id>"` for any entity when the user clicked **Bind Default Voice**. That wrote synthetic data that no generation pipeline can resolve, and the UI never showed a configured or missing voice state.
- The bind controls are disabled, both drawers state that no voice source is configured, and the workspace UI has no write path for placeholder voice bindings.

## Impact

Users cannot assign a real default voice to a character yet, so the **Audio-First Timing & SRT** workflow can analyze dialogue and export SRT but cannot synthesize speech with per-character voices. Disabled controls are explicit instead of silently writing placeholder values.

## Suggested next steps

1. Define a voice catalog contract in `crates/app` (for example a provider query returning `(provider, voice_id, display_name, language, preview_url)`), backed by configured TTS media providers or plugins.
2. Expose the catalog on `AppHandle` and add a voice picker in both Creative Studio drawers that writes a real `VoiceBinding` through `bind_entity_voice`, shows the current voice per speaker, and confirms the save with a toast or inline status.
3. Read the configured binding back into the Audio-First planner/synthesis path so scratch audio and speech generation consume `voice.provider` and `voice.voice_id`.
4. Re-enable the bind controls and update the user guide chapters 07 (both languages) once the catalog is available.
5. Closing condition: `bind_entity_voice` writes a provider-backed voice selected from the catalog, both drawers show the current voice and confirmation feedback, and a UI integration test covers selecting and saving a voice.

## Related

- [User guide: Creative Studio workflows (English)](../docs/user-guide/en/07-creative-studio-workflows.md)
- [User guide: Creative Studio workflows (Chinese)](../docs/user-guide/zh-CN/07-creative-studio-workflows.md)
- [UI module specification](../docs/architecture/modules/ui.md)
- [ui work order](../docs/migration/tasks/ui.md)
