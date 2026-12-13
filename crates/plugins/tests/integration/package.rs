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
