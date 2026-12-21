use semver::Version;
use types::AppError;

use plugins::{
    ConfigField, ConfigFieldType, ConfigValue, NodeBinding, PermissionGrants, PermissionLine,
    PermissionSet, PluginError, PluginErrorCode, PluginId, PluginMediaType, ProjectScope,
    PromptSource,
};

#[test]
fn plugin_id_accepts_dotted_lowercase_and_rejects_invalid_segments() {
    for valid in [
        "a.b",
        "example.preferences",
        "com.example.plugin-1",
        "openflow.media-provider",
    ] {
        let id = PluginId::parse(valid).unwrap();
        assert_eq!(id.as_str(), valid);
        assert_eq!(id.to_string(), valid);
    }

    let too_long = format!("example.{}", "a".repeat(90));
    let mut invalid = vec![
        String::new(),
        "a".to_owned(),
        "ab".to_owned(),
        "Example.preferences".to_owned(),
        "example.Preferences".to_owned(),
        "example..preferences".to_owned(),
        ".example".to_owned(),
        "example.".to_owned(),
        "example.-preferences".to_owned(),
        "example.preferences-".to_owned(),
        "example.preferences_1".to_owned(),
        "examples/preferences".to_owned(),
        "example prefs".to_owned(),
        "1example.preferences".to_owned(),
        "example.1preferences".to_owned(),
        too_long,
    ];
    invalid.push("x".repeat(97));

    for value in invalid {
        let error = PluginId::parse(&value).unwrap_err();
        assert_eq!(error.code(), PluginErrorCode::InvalidPackage);
    }
}

#[test]
fn permission_grants_intersect_declared_and_approved() {
    let declared = PermissionSet::default()
        .with_network_origins(vec![
            "https://api.example.com".to_owned(),
            "https://cdn.example.com".to_owned(),
        ])
        .with_node_read(true)
        .with_node_status(true)
        .with_browser_control_origins(vec!["https://app.example.com".to_owned()])
        .with_browser_external_origins(vec!["https://docs.example.com".to_owned()])
        .with_browser_signin_origins(vec!["https://login.example.com".to_owned()])
        .with_browser_attach(true);

    let approved = PermissionGrants::approve_all(&declared);
    assert_eq!(approved.lines(), declared.lines());
    assert!(approved.node_read());
    assert!(approved.node_status());
    assert!(!approved.node_output());
    assert!(approved.permits_origin("https://api.example.com"));
    assert!(!approved.permits_origin("https://other.example.com"));

    let narrowed = PermissionSet::default()
        .with_network_origins(vec!["https://api.example.com".to_owned()])
        .with_node_read(true)
        .with_node_output(true);

    let intersected = approved.intersect(&narrowed);
    assert_eq!(
        intersected.lines(),
        vec![
            PermissionLine::NetworkOrigin("https://api.example.com".to_owned()),
            PermissionLine::NodeRead,
        ]
    );
    assert!(!intersected.node_status());
    assert!(!intersected.node_output());
    assert!(!intersected.browser_attach());

    let empty = PermissionGrants::approve_all(&PermissionSet::default());
    assert!(empty.is_empty());
    assert!(PermissionSet::default().is_empty());
}

#[test]
fn permission_lines_are_canonical_and_deduplicated() {
    let permissions = PermissionSet::default()
        .with_network_origins(vec![
            "https://b.example.com".to_owned(),
            "https://a.example.com".to_owned(),
            "https://a.example.com".to_owned(),
        ])
        .with_node_read(true)
        .with_node_status(true)
        .with_node_output(true)
        .with_browser_control_origins(vec![
            "https://b.example.com".to_owned(),
            "https://a.example.com".to_owned(),
        ])
        .with_browser_external_origins(vec!["https://external.example.com".to_owned()])
        .with_browser_signin_origins(vec!["https://login.example.com".to_owned()])
        .with_browser_attach(true)
        .with_browser_capture(true);

    let expected = vec![
        PermissionLine::NetworkOrigin("https://a.example.com".to_owned()),
        PermissionLine::NetworkOrigin("https://b.example.com".to_owned()),
        PermissionLine::NodeRead,
        PermissionLine::NodeStatus,
        PermissionLine::NodeOutput,
        PermissionLine::BrowserControlOrigin("https://a.example.com".to_owned()),
        PermissionLine::BrowserControlOrigin("https://b.example.com".to_owned()),
        PermissionLine::BrowserExternalOrigin("https://external.example.com".to_owned()),
        PermissionLine::BrowserSigninOrigin("https://login.example.com".to_owned()),
        PermissionLine::BrowserAttach,
        PermissionLine::BrowserCapture,
    ];
    assert_eq!(permissions.lines(), expected);

    let grants = PermissionGrants::approve_all(&permissions);
    assert_eq!(grants.lines(), expected);
    assert_eq!(
        grants.canonical_permissions(),
        vec![
            "network_origin:https://a.example.com",
            "network_origin:https://b.example.com",
            "node_read",
            "node_status",
            "node_output",
            "browser_control_origin:https://a.example.com",
            "browser_control_origin:https://b.example.com",
            "browser_external_origin:https://external.example.com",
            "browser_signin_origin:https://login.example.com",
            "browser_attach",
            "browser_capture",
        ]
    );
}

#[test]
fn error_codes_map_to_stable_plugin_codes() {
    let cases = [
        (PluginErrorCode::InvalidPackage, "plugins.invalid_package"),
        (
            PluginErrorCode::IncompatibleVersion,
            "plugins.incompatible_version",
        ),
        (PluginErrorCode::NotNewer, "plugins.not_newer"),
        (
            PluginErrorCode::PermissionDenied,
            "plugins.permission_denied",
        ),
        (
            PluginErrorCode::CapabilityUnavailable,
            "plugins.capability_unavailable",
        ),
        (PluginErrorCode::ResourceLimit, "plugins.resource_limit"),
        (PluginErrorCode::Trap, "plugins.trap"),
        (PluginErrorCode::Timeout, "plugins.timeout"),
        (PluginErrorCode::Cancelled, "plugins.cancelled"),
        (
            PluginErrorCode::LegacyUnsupported,
            "plugins.legacy_unsupported",
        ),
        (PluginErrorCode::InvalidUi, "plugins.invalid_ui"),
        (PluginErrorCode::StaleHandle, "plugins.stale_handle"),
        (PluginErrorCode::ConfigConflict, "plugins.config_conflict"),
        (PluginErrorCode::NodeConflict, "plugins.node_conflict"),
        (PluginErrorCode::NodeBusy, "plugins.node_busy"),
        (PluginErrorCode::PluginBusy, "plugins.plugin_busy"),
        (PluginErrorCode::LeaseExpired, "plugins.lease_expired"),
        (PluginErrorCode::InvalidInput, "plugins.invalid_input"),
        (
            PluginErrorCode::KvLimitExceeded,
            "plugins.kv_limit_exceeded",
        ),
        (PluginErrorCode::ReadOnly, "plugins.read_only"),
    ];

    for (code, stable) in cases {
        assert_eq!(code.as_str(), stable);
        assert_eq!(code.error_code().as_str(), stable);
        assert_eq!(PluginErrorCode::from_stable_str(stable), Some(code));
    }

    assert_eq!(PluginErrorCode::from_stable_str("plugins.unknown"), None);
    assert_eq!(PluginErrorCode::from_stable_str("invalid_package"), None);
}

#[test]
fn upgrade_requires_strictly_newer_precedence() {
    let current = Version::parse("1.2.3").unwrap();
    assert!(Version::parse("1.2.4").unwrap() > current);
    assert!(Version::parse("1.3.0").unwrap() > current);
    assert!(Version::parse("2.0.0").unwrap() > current);

    let build_metadata_only = Version::parse("1.2.3+build.7").unwrap();
    assert_eq!(
        build_metadata_only.cmp_precedence(&current),
        std::cmp::Ordering::Equal
    );

    let prerelease = Version::parse("1.2.4-alpha.1").unwrap();
    assert!(prerelease > current);
    assert!(Version::parse("1.2.4").unwrap() > prerelease);
    assert!(Version::parse("1.2.2").unwrap() < current);
}

#[test]
fn config_field_rejects_type_mismatch_and_oversized_string() {
    let string_field = ConfigField::new(ConfigFieldType::String);
    assert_eq!(string_field.field_type(), ConfigFieldType::String);
    assert!(!string_field.is_required());
    assert_eq!(string_field.default_value(), None);
    assert!(
        string_field
            .validate_value(&ConfigValue::String("a".repeat(4096)))
            .is_ok()
    );
    let oversized = string_field
        .validate_value(&ConfigValue::String("a".repeat(4097)))
        .unwrap_err();
    assert_eq!(oversized.code(), PluginErrorCode::InvalidPackage);
    assert!(
        string_field
            .validate_value(&ConfigValue::Boolean(true))
            .is_err()
    );
    assert!(
        string_field
            .validate_value(&ConfigValue::Integer(1))
            .is_err()
    );

    let boolean_field = ConfigField::new(ConfigFieldType::Boolean)
        .with_default(ConfigValue::Boolean(false))
        .required(true);
    assert!(boolean_field.is_required());
    assert_eq!(
        boolean_field.default_value(),
        Some(&ConfigValue::Boolean(false))
    );
    assert!(boolean_field.validate_default().is_ok());

    let mismatched_default = ConfigField::new(ConfigFieldType::Integer)
        .with_default(ConfigValue::String("1".to_owned()));
    assert!(mismatched_default.validate_default().is_err());

    let integer_field = ConfigField::new(ConfigFieldType::Integer);
    assert!(
        integer_field
            .validate_value(&ConfigValue::Integer(-5))
            .is_ok()
    );
    assert!(
        integer_field
            .validate_value(&ConfigValue::String("5".to_owned()))
            .is_err()
    );
}

#[test]
fn node_binding_round_trips_all_scope_fields() {
    let project = ProjectScope::new(11, 4, 29);
    let binding = NodeBinding::new(
        project,
        "canvases/main.json",
        7,
        13,
        "image.generate",
        "node-revision-3",
        PluginMediaType::Image,
    )
    .with_action("open-image");

    assert_eq!(binding.project_id(), 11);
    assert_eq!(binding.epoch(), 4);
    assert_eq!(binding.read_revision(), 29);
    assert_eq!(binding.canvas_path(), "canvases/main.json");
    assert_eq!(binding.canvas_revision(), 7);
    assert_eq!(binding.canvas_snapshot_version(), 13);
    assert_eq!(binding.symbol(), "image.generate");
    assert_eq!(binding.node_revision(), "node-revision-3");
    assert_eq!(binding.media_type(), PluginMediaType::Image);
    assert_eq!(binding.action_id(), Some("open-image"));

    let without_action = NodeBinding::new(
        project,
        "canvases/other.json",
        2,
        3,
        "video.generate",
        "node-revision-9",
        PluginMediaType::Video,
    );
    assert_eq!(without_action.action_id(), None);
    assert_eq!(without_action.media_type(), PluginMediaType::Video);
}

#[test]
fn node_write_and_storage_permissions_follow_the_permission_pipeline() {
    let declared = PermissionSet::default()
        .with_node_write(true)
        .with_storage(true);
    let approved = PermissionGrants::approve_all(&declared);
    assert!(approved.node_write());
    assert!(approved.storage());
    assert!(approved.allows_node_write(PluginMediaType::Image));
    assert_eq!(
        approved.lines(),
        vec![PermissionLine::NodeWrite, PermissionLine::Storage]
    );
    assert_eq!(
        approved.canonical_permissions(),
        vec!["node_write".to_owned(), "storage".to_owned()]
    );

    let narrowed = PermissionSet::default().with_node_write(true);
    let intersected = approved.intersect(&narrowed);
    assert!(intersected.node_write());
    assert!(!intersected.storage());
    assert!(!intersected.is_empty());

    assert_eq!(PromptSource::new("text", "revision").text(), "text");
    assert_eq!(PromptSource::new("text", "revision").revision(), "revision");
}

#[test]
fn assistant_permissions_follow_the_permission_pipeline() {
    let declared = PermissionSet::default()
        .with_assistant_prompt(true)
        .with_assistant_prompt_replace(true)
        .with_assistant_input(true)
        .with_assistant_observe(true)
        .with_assistant_tools(true)
        .with_assistant_commands(true);
    assert!(declared.assistant_prompt());
    assert!(declared.assistant_prompt_replace());
    assert!(declared.assistant_input());
    assert!(declared.assistant_observe());
    assert!(declared.assistant_tools());
    assert!(declared.assistant_commands());
    assert_eq!(
        declared.lines(),
        vec![
            PermissionLine::AssistantPrompt,
            PermissionLine::AssistantPromptReplace,
            PermissionLine::AssistantInput,
            PermissionLine::AssistantObserve,
            PermissionLine::AssistantTools,
            PermissionLine::AssistantCommands,
        ]
    );

    let approved = PermissionGrants::approve_all(&declared);
    assert!(approved.assistant_prompt());
    assert!(approved.assistant_prompt_replace());
    assert!(approved.assistant_input());
    assert!(approved.assistant_observe());
    assert!(approved.assistant_tools());
    assert!(approved.assistant_commands());
    assert_eq!(
        approved.canonical_permissions(),
        vec![
            "assistant_prompt",
            "assistant_prompt_replace",
            "assistant_input",
            "assistant_observe",
            "assistant_tools",
            "assistant_commands",
        ]
    );

    let narrowed = PermissionSet::default().with_assistant_input(true);
    let intersected = approved.intersect(&narrowed);
    assert!(!intersected.assistant_prompt());
    assert!(intersected.assistant_input());
    assert!(!intersected.assistant_observe());
    assert!(!intersected.is_empty());
    assert!(PermissionGrants::default().is_empty());
}

#[test]
fn plugin_error_converts_to_app_error_with_stable_code() {
    let error = PluginError::new(PluginErrorCode::Timeout)
        .retryable(true)
        .with_detail_key("plugin.timeout");
    assert_eq!(error.to_string(), "plugins.timeout");
    assert!(error.is_retryable());

    let app_error: AppError = error.into();
    assert_eq!(app_error.code().as_str(), "plugins.timeout");
    assert!(app_error.retryable());

    let plain: AppError = PluginError::new(PluginErrorCode::StaleHandle).into();
    assert_eq!(plain.code().as_str(), "plugins.stale_handle");
    assert!(!plain.retryable());
}
