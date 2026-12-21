mod support;

use plugins::{
    PackageDigest, PackagePath, PluginErrorCode, PluginWorld, VerifiedPackage, inspect_package,
};

use support::{
    COMPONENT, CORE_MODULE, EN_LOCALE, Entry, INTERACTIVE_MANIFEST, ZipBuilder,
    interactive_entries, interactive_package, media_package, package_with,
};

fn assert_invalid(bytes: &[u8]) {
    let error = VerifiedPackage::parse(bytes).unwrap_err();
    assert_eq!(error.code(), PluginErrorCode::InvalidPackage);
}

fn package_with_entry(entry: Entry) -> Vec<u8> {
    let mut entries = interactive_entries();
    entries.push(entry);
    package_with(entries)
}

#[test]
fn package_accepts_interactive_and_media_provider_packages() {
    let bytes = interactive_package();
    let package = VerifiedPackage::parse(&bytes).unwrap();
    assert_eq!(package.manifest().id().as_str(), "example.preferences");
    assert_eq!(package.wasm(), COMPONENT);
    assert_eq!(package.locale_json("en"), Some(EN_LOCALE));
    assert!(package.locale_json("zh-CN").is_some());
    assert_eq!(
        package.asset(&PackagePath::parse("assets/logo.bin").unwrap()),
        Some(b"logo".as_slice())
    );
    assert_eq!(
        package.asset(&PackagePath::parse("assets/nested/note.txt").unwrap()),
        Some(b"note".as_slice())
    );
    let inspected = inspect_package(&bytes).unwrap();
    assert_eq!(inspected.digest(), &PackageDigest::from_bytes(&bytes));
    assert_eq!(inspected.archive_bytes(), bytes.len() as u64);
    assert!(inspected.unpacked_bytes() > 0);
    assert!(!inspected.abi_checked());
    assert_eq!(inspected.entry_count(), 6);

    let deflated = ZipBuilder::new()
        .with_entries(vec![
            Entry::deflated("plugin.toml", INTERACTIVE_MANIFEST),
            Entry::deflated("plugin.wasm", COMPONENT),
            Entry::deflated("i18n/en.json", EN_LOCALE),
            Entry::deflated("assets/logo.bin", b"logo"),
        ])
        .build();
    VerifiedPackage::parse(&deflated).unwrap();

    let media = VerifiedPackage::parse(&media_package()).unwrap();
    assert_eq!(media.manifest().world(), PluginWorld::MediaProvider);
    assert_eq!(media.manifest().id().as_str(), "example.media");
    assert_eq!(media.manifest().contributions().media_providers().len(), 1);
}

#[test]
fn package_digest_is_stable_and_covers_all_bytes() {
    let first = interactive_package();
    let second = interactive_package();
    assert_eq!(first, second);
    assert_eq!(
        VerifiedPackage::parse(&first).unwrap().digest(),
        &PackageDigest::from_bytes(&first)
    );
    assert_eq!(
        VerifiedPackage::parse(&first).unwrap().digest(),
        VerifiedPackage::parse(&second).unwrap().digest()
    );
    let mut changed_entries = interactive_entries();
    changed_entries[4] = Entry::stored("assets/logo.bin", b"other");
    let changed = package_with(changed_entries);
    assert_ne!(
        VerifiedPackage::parse(&first).unwrap().digest(),
        VerifiedPackage::parse(&changed).unwrap().digest()
    );
    let digest = PackageDigest::from_bytes(&first);
    assert_eq!(digest.to_hex().len(), 64);
    assert_eq!(PackageDigest::parse_hex(&digest.to_hex()).unwrap(), digest);
}

#[test]
fn package_requires_exactly_one_root_manifest_and_component() {
    let entries = interactive_entries();
    let without_manifest = entries
        .iter()
        .filter(|entry| entry.name.as_slice() != b"plugin.toml".as_slice())
        .cloned()
        .collect::<Vec<_>>();
    assert_invalid(&package_with(without_manifest));

    let entries = interactive_entries();
    let without_wasm = entries
        .iter()
        .filter(|entry| entry.name.as_slice() != b"plugin.wasm".as_slice())
        .cloned()
        .collect::<Vec<_>>();
    assert_invalid(&package_with(without_wasm));

    assert_invalid(&package_with_entry(Entry::stored(
        "nested/plugin.toml",
        INTERACTIVE_MANIFEST,
    )));
    assert_invalid(&package_with_entry(Entry::stored(
        "nested/plugin.wasm",
        COMPONENT,
    )));
    assert_invalid(&package_with_entry(Entry::stored(
        "plugin.toml.bak",
        INTERACTIVE_MANIFEST,
    )));
    let mut duplicate_manifest = interactive_entries();
    duplicate_manifest.push(Entry::stored("plugin.toml", INTERACTIVE_MANIFEST));
    assert_invalid(&package_with(duplicate_manifest));
}

#[test]
fn package_rejects_path_traversal_absolute_drive_and_backslash_names() {
    let long_segment = format!("assets/{}", "a".repeat(256)).into_bytes();
    let deep_path = format!("assets/{}/x", "d/".repeat(32)).into_bytes();
    let mut nul_name = b"assets/".to_vec();
    nul_name.extend_from_slice(b"x\0y");
    let mut invalid_utf8_name = b"assets/".to_vec();
    invalid_utf8_name.extend_from_slice(&[0xff, 0x78]);
    let invalid_names: Vec<Vec<u8>> = vec![
        b"../x".to_vec(),
        b"assets/../../x".to_vec(),
        b"/x".to_vec(),
        b"C:/x".to_vec(),
        b"assets\\x".to_vec(),
        b"assets//x".to_vec(),
        b"assets/./x".to_vec(),
        b"assets/../x".to_vec(),
        b"assets/x.".to_vec(),
        b"assets/x ".to_vec(),
        long_segment,
        nul_name,
        invalid_utf8_name,
        deep_path,
    ];
    for name in invalid_names {
        assert_invalid(&package_with_entry(Entry::stored(name, b"bad")));
    }
}

#[test]
fn package_rejects_symlink_and_special_entries() {
    for mode in [0o120777, 0o120644, 0o010644, 0o020644, 0o060644, 0o140644] {
        assert_invalid(&package_with_entry(
            Entry::stored("assets/link", b"target").with_unix_mode(mode),
        ));
    }
    assert_invalid(&package_with_entry(
        Entry::stored("assets/dir/", b"not-empty").with_unix_mode(0o040755),
    ));
}

#[test]
fn package_rejects_duplicate_case_folded_and_normalized_names() {
    let mut exact = interactive_entries();
    exact.push(Entry::stored("assets/logo.bin", b"logo"));
    assert_invalid(&package_with(exact));

    assert_invalid(&package_with_entry(Entry::stored(
        "assets/LOGO.bin",
        b"other",
    )));

    let single_normalized = package_with_entry(Entry::stored("assets/café.txt", b"one"));
    VerifiedPackage::parse(&single_normalized).unwrap();
    let mut normalized = interactive_entries();
    normalized.push(Entry::stored("assets/cafe\u{301}.txt", b"two"));
    normalized.push(Entry::stored("assets/café.txt", b"one"));
    assert_invalid(&package_with(normalized));
}

#[test]
fn package_rejects_file_directory_prefix_conflicts() {
    assert_invalid(&package_with_entry(Entry::stored("assets", b"file")));
    assert_invalid(&package_with_entry(Entry::stored(
        "assets/logo.bin/nested",
        b"file",
    )));

    let mut with_directory = interactive_entries();
    with_directory.push(Entry::stored("assets/logo.bin/", b"").with_unix_mode(0o040755));
    assert_invalid(&package_with(with_directory));

    let mut accepted = interactive_entries();
    accepted.push(Entry::stored("assets/", b"").with_unix_mode(0o040755));
    accepted.push(Entry::stored("assets/empty/", b"").with_unix_mode(0o040755));
    VerifiedPackage::parse(&package_with(accepted)).unwrap();
}

#[test]
fn package_rejects_reserved_device_names() {
    for name in [
        "assets/CON",
        "assets/con.txt",
        "assets/NUL",
        "assets/AUX.json",
        "assets/COM1.txt",
        "assets/com9",
        "assets/LPT9",
        "assets/lpt1.log",
    ] {
        assert_invalid(&package_with_entry(Entry::stored(name, b"bad")));
    }
}

#[test]
fn package_rejects_zip64_multi_volume_and_encrypted_archives() {
    assert_invalid(
        &ZipBuilder::new()
            .with_entries(interactive_entries())
            .with_zip64()
            .build(),
    );
    assert_invalid(
        &ZipBuilder::new()
            .with_entries(interactive_entries())
            .with_disk(1)
            .build(),
    );
    let mut encrypted = interactive_entries();
    encrypted[1] = Entry::stored("plugin.wasm", COMPONENT).encrypted();
    assert_invalid(&package_with(encrypted));
}

#[test]
fn package_rejects_entry_and_cumulative_expansion_over_limit() {
    let entry_over_limit = 20 * 1024 * 1024 + 1;
    assert_invalid(
        &ZipBuilder::new()
            .with_entries(interactive_entries())
            .with_entry(Entry::deflated_with_declared_size(
                "assets/huge.bin",
                vec![0_u8; entry_over_limit],
                entry_over_limit as u32,
            ))
            .build(),
    );

    assert_invalid(&package_with_entry(Entry::deflated_with_declared_size(
        "assets/expands.bin",
        vec![0_u8; 4096],
        16,
    )));

    let chunk = 8 * 1024 * 1024;
    let mut cumulative = interactive_entries();
    cumulative.push(Entry::deflated("assets/one.bin", vec![0_u8; chunk]));
    cumulative.push(Entry::deflated("assets/two.bin", vec![0_u8; chunk]));
    cumulative.push(Entry::deflated("assets/three.bin", vec![0_u8; chunk]));
    assert_invalid(&package_with(cumulative));

    let archive_over_limit = vec![0_u8; 20 * 1024 * 1024 + 1];
    let mut oversized_archive = interactive_entries();
    oversized_archive[1] = Entry::stored("plugin.wasm", archive_over_limit);
    assert_invalid(&package_with(oversized_archive));
}

#[test]
fn package_rejects_too_many_entries() {
    let mut entries = interactive_entries();
    entries.extend((0..2001).map(|index| Entry::stored(format!("assets/f{index}"), b"")));
    assert_invalid(&package_with(entries));
}

#[test]
fn package_rejects_local_header_central_directory_mismatch_and_bad_crc() {
    assert_invalid(&package_with_entry(
        Entry::stored("assets/mismatch", b"data").with_local_name("assets/other"),
    ));
    assert_invalid(&package_with_entry(
        Entry::stored("assets/bad-crc", b"data").with_crc(0xdead_beef),
    ));
    let overlap = ZipBuilder::new()
        .with_entries(interactive_entries())
        .with_entry(Entry::stored("assets/overlap", b"overlapping").overlapping_at(0))
        .build();
    assert_invalid(&overlap);
}

#[test]
fn package_rejects_core_module_instead_of_component() {
    let mut entries = interactive_entries();
    entries[1] = Entry::stored("plugin.wasm", CORE_MODULE);
    assert_invalid(&package_with(entries));

    let mut wrong_version = interactive_entries();
    wrong_version[1] = Entry::stored("plugin.wasm", b"\0asm\x0a\0\0\0");
    assert_invalid(&package_with(wrong_version));

    let mut truncated = interactive_entries();
    truncated[1] = Entry::stored("plugin.wasm", b"\0asm");
    assert_invalid(&package_with(truncated));
}

#[test]
fn package_rejects_unsupported_compression_methods() {
    assert_invalid(&package_with_entry(
        Entry::stored("assets/bzip2", b"data").with_method(12),
    ));
    assert_invalid(&package_with_entry(
        Entry::stored("assets/lzma", b"data").with_method(14),
    ));
}

#[test]
fn package_rejects_unknown_root_entries() {
    for name in [
        "readme.txt",
        "LICENSE",
        "assets.txt",
        "i18n/en.json.bak",
        "other/plugin.toml",
        "plugin.wasm.extra",
    ] {
        assert_invalid(&package_with_entry(Entry::stored(name, b"bad")));
    }
    assert_invalid(&package_with(
        interactive_entries()
            .into_iter()
            .chain([Entry::stored("other/", b"").with_unix_mode(0o040755)]),
    ));
}

#[test]
fn package_accepts_bounded_assets_and_locales() {
    let mut entries = interactive_entries();
    entries.push(Entry::stored("assets/image.png", vec![7_u8; 4096]));
    entries.push(Entry::stored(
        "assets/deep/nested/data.bin",
        vec![9_u8; 1024],
    ));
    let bytes = package_with(entries);
    let package = VerifiedPackage::parse(&bytes).unwrap();
    assert_eq!(
        package.asset(&PackagePath::parse("assets/deep/nested/data.bin").unwrap()),
        Some(vec![9_u8; 1024].as_slice())
    );

    let oversized_locale = format!(r#"{{"key":"{}"}}"#, "x".repeat(256 * 1024));
    let mut oversized = interactive_entries();
    oversized[3] = Entry::stored("i18n/zh-CN.json", oversized_locale);
    assert_invalid(&package_with(oversized));

    let oversized_manifest = format!("{INTERACTIVE_MANIFEST}\n# {}\n", "x".repeat(64 * 1024));
    let mut entries = interactive_entries();
    entries[0] = Entry::stored("plugin.toml", oversized_manifest);
    assert_invalid(&package_with(entries));

    let mut missing_english = interactive_entries();
    missing_english.retain(|entry| entry.name.as_slice() != b"i18n/en.json".as_slice());
    assert_invalid(&package_with(missing_english));

    let mut invalid_locale = interactive_entries();
    invalid_locale[2] = Entry::stored("i18n/en.json", b"[]");
    assert_invalid(&package_with(invalid_locale));
}

#[cfg(feature = "test-support")]
#[test]
fn fixture_components_build_and_package() {
    use plugins::test_support::{
        MEDIA_MANIFEST, SETTINGS_LOCALE_EN, SETTINGS_MANIFEST, interactive_limits,
        interactive_minimal, media_minimal, package,
    };

    for component in [interactive_minimal(), interactive_limits()] {
        let bytes = package(SETTINGS_MANIFEST, &component, &[("en", SETTINGS_LOCALE_EN)]);
        assert!(!bytes.is_empty());
        let inspected = inspect_package(&bytes).unwrap();
        assert_eq!(inspected.manifest().id().as_str(), "example.preferences");
        assert_eq!(inspected.entry_count(), 3);
        assert!(inspected.unpacked_bytes() > 0);
    }

    let media = package(
        MEDIA_MANIFEST,
        &media_minimal(),
        &[("en", SETTINGS_LOCALE_EN)],
    );
    assert!(!media.is_empty());
    let inspected = inspect_package(&media).unwrap();
    assert_eq!(inspected.manifest().id().as_str(), "example.media");
    assert_eq!(inspected.manifest().world(), PluginWorld::MediaProvider);
}

fn assistant_package_manifest(permissions: &str, assistant: &str) -> String {
    format!(
        r#"schema_version = 1
id = "example.assistant"
name = "Example Assistant"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
{permissions}

[contributions]

{assistant}
"#
    )
}

fn assistant_package_bytes(
    manifest: &str,
    locale: &str,
    extra: impl IntoIterator<Item = Entry>,
) -> Vec<u8> {
    let mut entries = vec![
        Entry::stored("plugin.toml", manifest),
        Entry::stored("plugin.wasm", COMPONENT),
        Entry::stored("i18n/en.json", locale),
    ];
    entries.extend(extra);
    package_with(entries)
}

fn assistant_skills_manifest(permissions: &str, assistant: &str) -> Vec<u8> {
    assistant_package_bytes(
        &assistant_package_manifest(permissions, assistant),
        "{}",
        Vec::<Entry>::new(),
    )
}

#[test]
fn package_accepts_assistant_skills_teams_tools_and_exposes_entries() {
    let manifest = assistant_package_manifest(
        "assistant_tools = true\n",
        r#"[contributions.assistant]
skills = true
teams = true

[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup"
parameters_schema = "tools/lookup.schema.json"
access = "read"
"#,
    );
    let bytes = assistant_package_bytes(
        &manifest,
        r#"{"tools.lookup":"Lookup"}"#,
        vec![
            Entry::stored("skills/helper/SKILL.md", b"skill body"),
            Entry::stored("skills/nested/a/b/c.txt", b"nested"),
            Entry::stored("teams/example/team.json", b"{}"),
            Entry::stored(
                "tools/lookup.schema.json",
                br#"{"type":"object","properties":{}}"#.as_slice(),
            ),
        ],
    );
    let package = VerifiedPackage::parse(&bytes).unwrap();
    let skills: Vec<_> = package
        .skills()
        .map(|(path, bytes)| (path.as_str().to_owned(), bytes.to_vec()))
        .collect();
    assert_eq!(skills.len(), 2);
    assert!(skills.contains(&(
        "skills/helper/SKILL.md".to_owned(),
        b"skill body".to_vec()
    )));
    assert!(skills.contains(&(
        "skills/nested/a/b/c.txt".to_owned(),
        b"nested".to_vec()
    )));
    let teams: Vec<_> = package
        .teams()
        .map(|(path, bytes)| (path.as_str().to_owned(), bytes.to_vec()))
        .collect();
    assert_eq!(
        teams,
        vec![("teams/example/team.json".to_owned(), b"{}".to_vec())]
    );
    let tools: Vec<_> = package
        .tools()
        .map(|(path, bytes)| (path.as_str().to_owned(), bytes.to_vec()))
        .collect();
    assert_eq!(
        tools,
        vec![(
            "tools/lookup.schema.json".to_owned(),
            br#"{"type":"object","properties":{}}"#.to_vec()
        )]
    );
}

#[test]
fn package_rejects_skills_and_teams_declared_or_present_mismatches() {
    assert_invalid(&assistant_skills_manifest(
        "",
        "[contributions.assistant]\nskills = true\n",
    ));
    assert_invalid(&assistant_skills_manifest(
        "",
        "[contributions.assistant]\nteams = true\n",
    ));
    assert_invalid(&assistant_package_bytes(
        &assistant_package_manifest("", "[contributions.assistant]\n"),
        "{}",
        vec![Entry::stored("skills/helper/SKILL.md", b"body")],
    ));
    assert_invalid(&assistant_package_bytes(
        &assistant_package_manifest("", "[contributions.assistant]\n"),
        "{}",
        vec![Entry::stored("teams/example/team.json", b"{}")],
    ));
    assert_invalid(&assistant_package_bytes(
        &assistant_package_manifest("", "[contributions.assistant]\nskills = true\n"),
        "{}",
        vec![Entry::stored("skills/", b"").with_unix_mode(0o040755)],
    ));
}

#[test]
fn package_enforces_assistant_skills_and_teams_limits() {
    let manifest = assistant_package_manifest(
        "",
        "[contributions.assistant]\nskills = true\nteams = true\n",
    );
    let mut too_many_skills = Vec::new();
    for index in 0..257 {
        too_many_skills.push(Entry::stored(
            format!("skills/skill-{index}/SKILL.md"),
            b"body",
        ));
    }
    assert_invalid(&assistant_package_bytes(&manifest, "{}", too_many_skills));

    let oversized_skill = vec![b'a'; 4 * 1024 * 1024 + 1];
    assert_invalid(&assistant_package_bytes(
        &manifest,
        "{}",
        vec![Entry::stored("skills/helper/SKILL.md", oversized_skill)],
    ));

    assert_invalid(&assistant_package_bytes(
        &manifest,
        "{}",
        vec![
            Entry::stored("skills/a/b/c/d/e/SKILL.md", b"body"),
            Entry::stored("teams/example/team.json", b"{}"),
        ],
    ));

    let mut too_many_teams = vec![Entry::stored("skills/helper/SKILL.md", b"body")];
    for index in 0..513 {
        too_many_teams.push(Entry::stored(
            format!("teams/file-{index}.json"),
            b"{}",
        ));
    }
    assert_invalid(&assistant_package_bytes(&manifest, "{}", too_many_teams));

    let oversized_team = vec![b'a'; 4 * 1024 * 1024 + 1];
    assert_invalid(&assistant_package_bytes(
        &manifest,
        "{}",
        vec![
            Entry::stored("skills/helper/SKILL.md", b"body"),
            Entry::stored("teams/example/team.json", oversized_team),
        ],
    ));
    assert_invalid(&assistant_package_bytes(
        &manifest,
        "{}",
        vec![
            Entry::stored("skills/helper/SKILL.md", b"body"),
            Entry::stored("teams/a/b/c/d/e/f/g/h/i/team.json", b"{}"),
        ],
    ));
}

#[test]
fn package_enforces_assistant_tool_schema_limits_and_exists() {
    let manifest = assistant_package_manifest(
        "assistant_tools = true\n",
        r#"[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup"
parameters_schema = "tools/lookup.schema.json"
access = "read"
"#,
    );
    let locale = r#"{"tools.lookup":"Lookup"}"#;
    assert_invalid(&assistant_package_bytes(&manifest, locale, Vec::<Entry>::new()));
    assert_invalid(&assistant_package_bytes(
        &manifest,
        locale,
        vec![Entry::stored("tools/other.schema.json", b"{}")],
    ));
    let oversized_schema = format!(r#"{{"pad":"{}"}}"#, "a".repeat(64 * 1024));
    assert_invalid(&assistant_package_bytes(
        &manifest,
        locale,
        vec![Entry::stored("tools/lookup.schema.json", oversized_schema)],
    ));
    assert_invalid(&assistant_package_bytes(
        &manifest,
        locale,
        vec![Entry::stored("tools/lookup.schema.json", b"[]")],
    ));
    assert_invalid(&assistant_package_bytes(
        &manifest,
        locale,
        vec![Entry::stored("tools/lookup.schema.json", b"{")],
    ));
    assert_invalid(&assistant_package_bytes(&manifest, "{}", vec![Entry::stored(
        "tools/lookup.schema.json",
        b"{}",
    )]));

    let mut too_many_schemas = vec![Entry::stored("tools/lookup.schema.json", b"{}")];
    for index in 0..32 {
        too_many_schemas.push(Entry::stored(
            format!("tools/extra-{index}.schema.json"),
            b"{}",
        ));
    }
    assert_invalid(&assistant_package_bytes(&manifest, locale, too_many_schemas));
}

#[test]
fn package_validates_assistant_tool_and_command_translation_keys() {
    let tool_manifest = assistant_package_manifest(
        "assistant_tools = true\n",
        r#"[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup"
parameters_schema = "tools/lookup.schema.json"
access = "read"
"#,
    );
    VerifiedPackage::parse(&assistant_package_bytes(
        &tool_manifest,
        r#"{"tools.lookup":"Lookup"}"#,
        vec![Entry::stored("tools/lookup.schema.json", b"{}")],
    ))
    .unwrap();
    assert_invalid(&assistant_package_bytes(
        &tool_manifest,
        "{}",
        vec![Entry::stored("tools/lookup.schema.json", b"{}")],
    ));

    let command_manifest = assistant_package_manifest(
        "assistant_commands = true\n",
        r#"[contributions.assistant]
short_name = "helper"

[[contributions.assistant.commands]]
name = "mode"
label_key = "commands.mode.label"
description_key = "commands.mode.description"
"#,
    );
    for locale in [
        r#"{"commands.mode.label":"Mode"}"#,
        r#"{"commands.mode.description":"Switch mode"}"#,
    ] {
        assert_invalid(&assistant_package_bytes(
            &command_manifest,
            locale,
            Vec::<Entry>::new(),
        ));
    }
    VerifiedPackage::parse(&assistant_package_bytes(
        &command_manifest,
        r#"{"commands.mode.label":"Mode","commands.mode.description":"Switch mode"}"#,
        Vec::<Entry>::new(),
    ))
    .unwrap();
}
