use std::collections::{BTreeMap, BTreeSet};

use plugins::{
    ConfigFieldType, Localization, MAX_CONFIG_STRING_BYTES, PluginErrorCode, PluginMediaType,
    PluginWorld, merge_config_json, parse_localization, parse_manifest, require_newer_version,
    validate_config_json, validate_localization,
};

const SETTINGS_MANIFEST: &str = r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.2.3"
world = "interactive-plugin"
wit_version = "1.0.0"

[permissions]
network_origins = ["HTTPS://API.Example.COM:443", "https://cdn.example.com", "https://api.example.com"]
node_read = true
node_status = true
browser_control_origins = ["https://app.example.com"]

[contributions]
settings_page = true

[[contributions.node_actions]]
id = "open-image"
label_key = "actions.open"
node_types = ["image", "video"]

[config.fields.compact]
type = "boolean"
default = false

[config.fields.count]
type = "integer"
default = 3

[config.fields.title]
type = "string"
required = true
"#;

fn manifest_template(
    id: &str,
    name: &str,
    version: &str,
    world: &str,
    wit_version: &str,
) -> String {
    format!(
        r#"schema_version = 1
id = "{id}"
name = "{name}"
version = "{version}"
world = "{world}"
wit_version = "{wit_version}"
"#
    )
}

fn assert_invalid(result: Result<impl std::fmt::Debug, plugins::PluginError>) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), PluginErrorCode::InvalidPackage);
}

#[test]
fn manifest_parses_minimal_settings_page_package() {
    let manifest = parse_manifest(SETTINGS_MANIFEST).unwrap();
    assert_eq!(manifest.schema_version(), 1);
    assert_eq!(manifest.id().as_str(), "example.preferences");
    assert_eq!(manifest.name(), "Example Preferences");
    assert_eq!(manifest.version().to_string(), "1.2.3");
    assert_eq!(manifest.world(), PluginWorld::Interactive);
    assert_eq!(manifest.wit_version().to_string(), "1.0.0");
    assert!(manifest.permissions().node_read());
    assert!(manifest.permissions().node_status());
    assert_eq!(
        manifest.permissions().network_origins(),
        &BTreeSet::from([
            "https://api.example.com".to_owned(),
            "https://cdn.example.com".to_owned(),
        ])
    );
    assert_eq!(
        manifest
            .permissions()
            .browser_control_origins()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["https://app.example.com".to_owned()]
    );
    assert!(manifest.contributions().settings_page());
    let actions = manifest.contributions().node_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id(), "open-image");
    assert_eq!(actions[0].label_key(), "actions.open");
    assert_eq!(
        actions[0].node_types().iter().cloned().collect::<Vec<_>>(),
        vec![PluginMediaType::Image, PluginMediaType::Video]
    );
    let fields = manifest.config_fields();
    assert_eq!(fields.len(), 3);
    assert_eq!(
        fields.get("compact").unwrap().field_type(),
        ConfigFieldType::Boolean
    );
    assert_eq!(
        fields.get("count").unwrap().default_value(),
        Some(&plugins::ConfigValue::Integer(3))
    );
    assert!(fields.get("title").unwrap().is_required());

    assert_eq!(
        validate_config_json(&manifest, r#"{"title":"Hello","count":5}"#).unwrap(),
        r#"{"compact":false,"count":5,"title":"Hello"}"#
    );
    assert_invalid(validate_config_json(&manifest, "{}"));
    assert_invalid(validate_config_json(
        &manifest,
        r#"{"title":"Hello","extra":1}"#,
    ));
    assert_invalid(validate_config_json(
        &manifest,
        r#"{"title":"Hello","count":3.5}"#,
    ));
    assert_invalid(validate_config_json(
        &manifest,
        r#"{"title":"Hello","title":"Other"}"#,
    ));
    assert_invalid(validate_config_json(
        &manifest,
        r#"{"title":"Hello","count":-1.0}"#,
    ));
    let oversized = format!(
        r#"{{"title":"{}"}}"#,
        "x".repeat(MAX_CONFIG_STRING_BYTES + 1)
    );
    assert_invalid(validate_config_json(&manifest, &oversized));

    assert_eq!(
        merge_config_json(
            &manifest,
            Some(r#"{"title":"Stored","future":{"x":1},"compact":true}"#),
            r#"{"title":"Incoming","count":9}"#
        )
        .unwrap(),
        r#"{"compact":false,"count":9,"future":{"x":1},"title":"Incoming"}"#
    );
    assert_invalid(merge_config_json(
        &manifest,
        None,
        r#"{"title":"Hello","future":1}"#,
    ));
    assert_invalid(merge_config_json(&manifest, None, r#"{"count":1}"#));
    assert_invalid(merge_config_json(
        &manifest,
        Some("{"),
        r#"{"title":"Hello"}"#,
    ));
    assert_invalid(merge_config_json(
        &manifest,
        None,
        r#"{"title":"A","title":"B"}"#,
    ));
}

#[test]
fn manifest_rejects_unknown_keys_and_schema_versions() {
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"
unexpected = true
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[permissions]
unknown = true
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[contributions]
unknown = true
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[config.fields.compact]
type = "boolean"
unknown = true
"#,
    ));
    for schema_version in [0, 2, u32::MAX] {
        let text = format!(
            r#"schema_version = {schema_version}
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"
"#
        );
        assert_invalid(parse_manifest(&text));
    }
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
id = "example.other"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"
"#,
    ));
}

#[test]
fn manifest_rejects_invalid_ids_versions_and_worlds() {
    for id in [
        "",
        "ab",
        "Example.preferences",
        "example.Preferences",
        "example",
        "example..preferences",
        ".example",
        "example.",
        "example.-preferences",
        "example.preferences-",
        "example.preferences_1",
        "example/preferences",
        "example prefs",
        "1example.preferences",
        "example.1preferences",
    ] {
        assert_invalid(parse_manifest(&manifest_template(
            id,
            "Example Preferences",
            "1.0.0",
            "interactive-plugin",
            "1.0.0",
        )));
    }
    let too_long = format!("example.{}", "a".repeat(90));
    assert_invalid(parse_manifest(&manifest_template(
        &too_long,
        "Example Preferences",
        "1.0.0",
        "interactive-plugin",
        "1.0.0",
    )));
    for version in ["1", "1.0", "not-semver", "01.0.0", ""] {
        assert_invalid(parse_manifest(&manifest_template(
            "example.preferences",
            "Example Preferences",
            version,
            "interactive-plugin",
            "1.0.0",
        )));
    }
    for world in ["interactive", "unknown-plugin", ""] {
        assert_invalid(parse_manifest(&manifest_template(
            "example.preferences",
            "Example Preferences",
            "1.0.0",
            world,
            "1.0.0",
        )));
    }
    let error = parse_manifest(&manifest_template(
        "example.preferences",
        "Example Preferences",
        "1.0.0",
        "interactive-plugin",
        "2.0.0",
    ))
    .unwrap_err();
    assert_eq!(error.code(), PluginErrorCode::IncompatibleVersion);
    let error = parse_manifest(&manifest_template(
        "example.preferences",
        "Example Preferences",
        "1.0.0",
        "interactive-plugin",
        "not-semver",
    ))
    .unwrap_err();
    assert_eq!(error.code(), PluginErrorCode::IncompatibleVersion);
    assert_invalid(parse_manifest(&manifest_template(
        "example.preferences",
        "",
        "1.0.0",
        "interactive-plugin",
        "1.0.0",
    )));
    let long_name = "a".repeat(129);
    assert_invalid(parse_manifest(&manifest_template(
        "example.preferences",
        &long_name,
        "1.0.0",
        "interactive-plugin",
        "1.0.0",
    )));
    assert_invalid(parse_manifest(&manifest_template(
        "example.preferences",
        "Line\nBreak",
        "1.0.0",
        "interactive-plugin",
        "1.0.0",
    )));
}

#[test]
fn manifest_requires_unique_node_action_ids_and_media_providers() {
    let duplicate_actions = r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[[contributions.node_actions]]
id = "open-image"
label_key = "actions.open"
node_types = ["image"]

[[contributions.node_actions]]
id = "open-image"
label_key = "actions.open-video"
node_types = ["video"]
"#;
    assert_invalid(parse_manifest(duplicate_actions));

    for id in ["Open", "-open", "open-", "open/action", "", "open action"] {
        let text = format!(
            r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[[contributions.node_actions]]
id = "{id}"
label_key = "actions.open"
node_types = ["image"]
"#
        );
        assert_invalid(parse_manifest(&text));
    }
    for label_key in ["", "actions open", "actions/open", "actions.open!"] {
        let text = format!(
            r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[[contributions.node_actions]]
id = "open-image"
label_key = "{label_key}"
node_types = ["image"]
"#
        );
        assert_invalid(parse_manifest(&text));
    }
    for node_types in [
        "node_types = []",
        "node_types = [\"image\", \"image\"]",
        "node_types = [\"document\"]",
    ] {
        let text = format!(
            r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[[contributions.node_actions]]
id = "open-image"
label_key = "actions.open"
{node_types}
"#
        );
        assert_invalid(parse_manifest(&text));
    }

    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[contributions]
settings_page = true

[[contributions.media_providers]]
id = "example-media"
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[contributions]

[[contributions.node_actions]]
id = "open-image"
label_key = "actions.open"
node_types = ["image"]

[[contributions.media_providers]]
id = "example-media"
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[contributions]

[[contributions.media_providers]]
id = "example-media"
"#,
    ));
    assert_invalid(parse_manifest(
        r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[contributions]

[[contributions.media_providers]]
id = "example-media"

[[contributions.media_providers]]
id = "example-media"
"#,
    ));
    let media = parse_manifest(
        r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[contributions]

[[contributions.media_providers]]
id = "example-media"
"#,
    )
    .unwrap();
    assert_eq!(media.world(), PluginWorld::MediaProvider);
    assert_eq!(media.contributions().media_providers().len(), 1);
    assert_eq!(
        media.contributions().media_providers()[0].id(),
        "example-media"
    );
}

#[test]
fn manifest_validates_static_labels_in_english_dictionary() {
    let manifest = parse_manifest(SETTINGS_MANIFEST).unwrap();
    let mut localization = Localization::default();
    localization.insert(
        "en".to_owned(),
        BTreeMap::from([("actions.open".to_owned(), "Open image".to_owned())]),
    );
    validate_localization(&manifest, &localization).unwrap();

    let mut missing = Localization::default();
    missing.insert(
        "zh-CN".to_owned(),
        BTreeMap::from([("actions.open".to_owned(), "打开图片".to_owned())]),
    );
    assert_invalid(validate_localization(&manifest, &missing));

    let mut other_key = Localization::default();
    other_key.insert(
        "en".to_owned(),
        BTreeMap::from([("actions.other".to_owned(), "Other".to_owned())]),
    );
    assert_invalid(validate_localization(&manifest, &other_key));

    assert_eq!(
        parse_localization("en", br#"{"actions.open":"Open"}"#).unwrap(),
        BTreeMap::from([("actions.open".to_owned(), "Open".to_owned())])
    );
    assert_eq!(
        parse_localization("zh-CN", "{\"actions.open\":\"打开\"}".as_bytes()).unwrap(),
        BTreeMap::from([("actions.open".to_owned(), "打开".to_owned())])
    );
    assert_invalid(parse_localization("en", b"[]"));
    assert_invalid(parse_localization("en", b"\"text\""));
    assert_invalid(parse_localization("en", br#"{"actions.open":1}"#));
    assert_invalid(parse_localization(
        "en",
        br#"{"actions.open":"A","actions.open":"B"}"#,
    ));
    let long_key = format!(r#"{{"{}":"value"}}"#, "k".repeat(129));
    assert_invalid(parse_localization("en", long_key.as_bytes()));
    let long_value = format!(r#"{{"key":"{}"}}"#, "v".repeat(4097));
    assert_invalid(parse_localization("en", long_value.as_bytes()));
    for locale in ["", "../en", "en/US", "1en"] {
        assert_invalid(parse_localization(locale, br#"{"key":"value"}"#));
    }
}

#[test]
fn manifest_rejects_config_field_type_mismatches() {
    for field in [
        "[config.fields.compact]\ntype = \"string\"\ndefault = 3\n",
        "[config.fields.compact]\ntype = \"boolean\"\ndefault = \"yes\"\n",
        "[config.fields.compact]\ntype = \"integer\"\ndefault = 1.5\n",
        "[config.fields.compact]\ntype = \"integer\"\ndefault = \"3\"\n",
        "[config.fields.compact]\ntype = \"number\"\ndefault = 1\n",
        "[config.fields.compact]\ndefault = true\n",
        "[config.fields.compact]\ntype = \"string\"\ndefault = [\"a\"]\n",
        "[config.fields.\"bad key\"]\ntype = \"boolean\"\n",
        "[config.fields.compact]\ntype = \"boolean\"\nrequired = \"yes\"\n",
    ] {
        let text = format!(
            r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

{field}"#
        );
        assert_invalid(parse_manifest(&text));
    }
    let long_default = format!(
        "[config.fields.compact]\ntype = \"string\"\ndefault = \"{}\"\n",
        "x".repeat(MAX_CONFIG_STRING_BYTES + 1)
    );
    let text = format!(
        r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

{long_default}"#
    );
    assert_invalid(parse_manifest(&text));
}

#[test]
fn upgrade_requires_strictly_newer_precedence() {
    require_newer_version("1.0.0", "1.0.1").unwrap();
    require_newer_version("1.0.0", "1.1.0").unwrap();
    require_newer_version("1.0.0", "2.0.0").unwrap();
    for incoming in ["1.0.0", "0.9.9", "1.0.0+build.2", "1.0.0-alpha"] {
        let error = require_newer_version("1.0.0", incoming).unwrap_err();
        assert_eq!(error.code(), PluginErrorCode::NotNewer);
    }
    assert_invalid(require_newer_version("1.0.0", "not-semver"));
    assert_invalid(require_newer_version("not-semver", "1.0.1"));
}

fn media_manifest(wit_version: &str, permissions: &str) -> String {
    format!(
        "{}[permissions]
{permissions}
[contributions]

[[contributions.media_providers]]
id = \"example.media\"
",
        manifest_template(
            "example.media",
            "Example Media",
            "1.0.0",
            "media-provider-plugin",
            wit_version
        )
    )
}

#[test]
fn wit_1_2_is_accepted_for_media_packages_only() {
    let media = parse_manifest(&media_manifest("1.2.0", "")).expect("media 1.2");
    assert_eq!(media.wit_version().to_string(), "1.2.0");

    let interactive = manifest_template(
        "example.preferences",
        "Example Preferences",
        "1.0.0",
        "interactive-plugin",
        "1.2.0",
    );
    assert_eq!(
        parse_manifest(&interactive).unwrap_err().code(),
        PluginErrorCode::IncompatibleVersion
    );
}

#[test]
fn interactive_wit_1_3_accepts_new_permissions_only() {
    let manifest_text = r#"schema_version = 1
id = "example.enhance"
name = "Example Enhance"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.3.0"

[permissions]
node_read = true
node_write = true
storage = true
"#;
    let manifest = parse_manifest(manifest_text).expect("interactive 1.3 manifest");
    assert_eq!(manifest.wit_version().to_string(), "1.3.0");
    assert!(manifest.permissions().node_write());
    assert!(manifest.permissions().storage());
    assert_eq!(
        manifest.permissions().lines(),
        vec![
            plugins::PermissionLine::NodeRead,
            plugins::PermissionLine::NodeWrite,
            plugins::PermissionLine::Storage,
        ]
    );
    let grants = plugins::PermissionGrants::approve_all(manifest.permissions());
    assert!(grants.allows_node_write(PluginMediaType::Image));
    assert!(grants.storage());
    assert_eq!(
        grants.canonical_permissions(),
        vec![
            "node_read".to_owned(),
            "node_write".to_owned(),
            "storage".to_owned(),
        ]
    );

    let legacy = manifest_text.replace("wit_version = \"1.3.0\"", "wit_version = \"1.0.0\"");
    assert_eq!(
        parse_manifest(&legacy).unwrap_err().code(),
        PluginErrorCode::IncompatibleVersion
    );
    for world in ["browser-plugin", "media-provider-plugin"] {
        let other = manifest_text.replace("interactive-plugin", world);
        assert_eq!(
            parse_manifest(&other).unwrap_err().code(),
            PluginErrorCode::IncompatibleVersion
        );
    }
    let browser = manifest_text
        .replace("interactive-plugin", "browser-plugin")
        .replace("wit_version = \"1.3.0\"", "wit_version = \"1.0.0\"");
    assert_eq!(
        parse_manifest(&browser).unwrap_err().code(),
        PluginErrorCode::IncompatibleVersion
    );
    let media = manifest_text
        .replace("interactive-plugin", "media-provider-plugin")
        .replace("wit_version = \"1.3.0\"", "wit_version = \"1.2.0\"");
    assert_eq!(
        parse_manifest(&media).unwrap_err().code(),
        PluginErrorCode::IncompatibleVersion
    );
    for permission in ["node_write = true\n", "storage = true\n"] {
        let legacy = manifest_text
            .replace("wit_version = \"1.3.0\"", "wit_version = \"1.0.0\"")
            .replace("node_write = true\n", "")
            .replace("storage = true\n", "")
            + permission;
        assert_eq!(
            parse_manifest(&legacy).unwrap_err().code(),
            PluginErrorCode::IncompatibleVersion
        );
    }
}

#[test]
fn loopback_is_a_1_2_media_permission() {
    let manifest =
        parse_manifest(&media_manifest("1.2.0", "loopback = true\n")).expect("loopback permission");
    assert!(manifest.permissions().loopback());
    assert!(!manifest.permissions().lines().is_empty());
    assert_eq!(
        plugins::PermissionGrants::approve_all(manifest.permissions()).canonical_permissions(),
        vec!["loopback".to_owned()]
    );

    for wit_version in ["1.0.0", "1.1.0"] {
        let error = parse_manifest(&media_manifest(wit_version, "loopback = true\n"))
            .expect_err("loopback needs 1.2");
        assert_eq!(error.code(), PluginErrorCode::IncompatibleVersion);
    }
    let interactive = format!(
        "{}[permissions]
loopback = true
",
        manifest_template(
            "example.preferences",
            "Example Preferences",
            "1.0.0",
            "interactive-plugin",
            "1.0.0",
        )
    );
    assert_eq!(
        parse_manifest(&interactive).unwrap_err().code(),
        PluginErrorCode::IncompatibleVersion
    );
}
