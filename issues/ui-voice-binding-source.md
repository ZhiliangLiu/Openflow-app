# A voice bound to an entity has no effect, and no voice catalog or picker exists

Module: ui

## Background

In `master`, an audio model could declare its voices as `voices: { title, voice }[]` (`master:packages/providers/types.d.ts`), and the provider test panel offered them in a select (`master:apps/web/src/components/settings/panels/mediaModel/providerTestPanel.vue`). Voices were a property of a model and were not attached to characters.

The project model adds a default voice per entity: `VoiceBinding { provider, voice_id, reference_audio, speech_rate, pitch_semitones, emotion_default }` in `crates/project-model/src/schema.rs`. It is parsed from and written to entity XML as `<voice provider="..." voice-id="..." ... />`, and `resources/skills/protocol/entity/SKILL.md` tells the assistant to write that element for TTS and speaker bindings. The implementation stops at the file format: there is no source of valid voice IDs to choose from, so neither the interface nor generation uses the binding.

## Current gap

- **No effect on generation.** `Entity::voice()` is read only by `crates/project-model/tests/integration/semantic_creative.rs`. When an audio prompt references a character or voice entity, `push_voice_slot` in `crates/project-model/src/compiler.rs` binds only the selected variant's audio sample as a `voice-reference` input. The bound voice ID, speech rate, pitch, emotion and reference audio never reach `providers::AudioRequest`.
- **No voice catalog.** Neither the provider contracts nor the `media-provider-plugin` world has a query for the voices of a provider or model.
- **No interface.** `SemanticInspector` (`crates/ui/src/workspace/semantic_inspector.rs`), which edits an entity's variants, descriptions and aliases, neither shows nor edits the binding.
- **No validation.** `VoiceBinding::parse_from_entity_xml` checks only that `provider` and `voice-id` are not empty, so a binding can name a provider or voice that does not exist, without a diagnostic.

## Impact

A user who asks the assistant to give a character a voice gets a saved `<voice>` element, but speech generated for that character ignores it and no message says so. An invented or mistyped voice ID is not noticed either. Until this is closed, a consistent voice needs an audio sample on the entity variant or a voice parameter set on each audio node, where the model supports them. No data is lost.

## Suggested next steps

1. `providers` and `plugins`: define a voice catalog contract that returns, per provider and model, the voice ID, display name, and optional language and preview. Back it with the configured audio providers, and with plugins through a new WIT minor version that keeps existing components working. `app` exposes the catalog to `ui`.
2. `project-model` and `app`: apply the binding when an audio generation references the entity. Use it only when the node's provider matches the binding, map each value to a parameter the model's schema declares, and report values that cannot be applied. Keep the rules in [compile by context](../docs/architecture/modules/project-model.md#compile-by-context): an explicit node parameter wins with a warning, and an entity ID is never used as a voice ID. Define there how a bound voice and a variant audio sample combine, and add the `<voice>` element to the [entity XML](../docs/architecture/modules/project-model.md#entity-xml) specification.
3. `app`: check stored bindings against the catalog and report an unknown provider or voice as a diagnostic. Keep the stored value, and do not report it as unknown when the catalog cannot be loaded.
4. `ui`: add a voice field with a picker to `SemanticInspector` for character and voice entities. It shows the current voice, offers catalog entries, allows clearing the binding, marks an unavailable voice, and saves through the same `commit_patch` path as the other entity fields. Add en and zh-CN strings, and update the entity chapter of the user guide in both languages and the entity skill.
5. Closing condition: `cargo test -p app --locked --test integration semantic_generation_compile::` passes with new cases in which a fake audio provider receives the bound voice ID for a referenced character, an explicit node parameter wins, and an unknown voice reports a diagnostic; and `cargo test -p ui --locked --test integration semantic_library_ui::` passes with a new case that picks a catalog voice in the inspector, saves it to the entity XML and shows it after reopening.

## Related

- [ui module specification](../docs/architecture/modules/ui.md)
- [ui work order](../docs/migration/tasks/ui.md)
- [project-model module specification](../docs/architecture/modules/project-model.md)
- [providers module specification](../docs/architecture/modules/providers.md)
- [plugins module specification](../docs/architecture/modules/plugins.md)
- [entity protocol skill](../resources/skills/protocol/entity/SKILL.md)
- [User guide: semantic library and entities (English)](../docs/user-guide/en/03-semantic-library-and-entities.md)
- [User guide: semantic library and entities (Chinese)](../docs/user-guide/zh-CN/03-semantic-library-and-entities.md)
