use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use connectors::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};
use connectors::mcp::McpServerId;
use connectors::mcp_bundle::{
    McpBundle, McpBundleDestination, McpBundleDigest, McpBundleEnvironment, McpBundleFieldType,
    McpBundlePlatform, McpBundlePlatformStatus, McpBundlePublication, McpBundleRecord,
    McpBundleRuntime, McpBundleRuntimeKind, McpBundleRuntimeStatus, McpBundleServerType,
    McpBundleSignatureStatus, McpBundleState, McpBundleTreeDigest, McpBundleTreeEntry,
    McpBundleValue, McpBundleValues,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use types::CancellationToken;
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn context(seconds: u64) -> RequestContext {
    RequestContext::new(
        Instant::now() + Duration::from_secs(seconds),
        CancellationToken::new(),
    )
}

fn cancelled_context() -> RequestContext {
    let token = CancellationToken::new();
    token.cancel();
    RequestContext::new(Instant::now() + Duration::from_secs(30), token)
}

fn kind<T>(result: Result<T, ConnectorError>) -> ConnectorErrorCode {
    match result {
        Ok(_) => panic!("operation should fail"),
        Err(error) => error.kind(),
    }
}

fn environment(platform: McpBundlePlatform) -> McpBundleEnvironment {
    McpBundleEnvironment::new(platform)
        .with_home("/home/tester")
        .with_desktop("/home/tester/Desktop")
        .with_documents("/home/tester/Documents")
        .with_downloads("/home/tester/Downloads")
        .with_runtime(McpBundleRuntime::new(
            McpBundleRuntimeKind::Node,
            "20.11.1",
            "/opt/runtimes/node",
        ))
        .with_runtime(McpBundleRuntime::new(
            McpBundleRuntimeKind::Python,
            "3.12.4",
            "/opt/runtimes/python3",
        ))
}

fn environment_with_runtime(platform: McpBundlePlatform, version: &str) -> McpBundleEnvironment {
    McpBundleEnvironment::new(platform)
        .with_home("/home/tester")
        .with_runtime(McpBundleRuntime::new(
            McpBundleRuntimeKind::Node,
            version,
            "/opt/runtimes/node",
        ))
}

fn environment_without_runtimes(platform: McpBundlePlatform) -> McpBundleEnvironment {
    McpBundleEnvironment::new(platform).with_home("/home/tester")
}

fn destination(temp: &TempDir) -> McpBundleDestination {
    let bundle_id = Uuid::new_v4();
    let directory = temp
        .path()
        .join("connector-mcpb")
        .join(bundle_id.to_string());
    McpBundleDestination::new(bundle_id, directory).expect("valid destination")
}

fn zip_entries(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, mode) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default().unix_permissions(*mode))
            .expect("zip entry");
        writer.write_all(data).expect("zip data");
    }
    writer.finish().expect("zip finish").into_inner()
}

fn bundle_zip_with_modes(manifest: &Value, files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let manifest = serde_json::to_vec(manifest).expect("manifest json");
    let mut entries: Vec<(&str, &[u8], u32)> = vec![("manifest.json", &manifest, 0o644)];
    for (name, data, mode) in files {
        entries.push((name, data, *mode));
    }
    zip_entries(&entries)
}

fn bundle_zip(manifest: &Value, files: &[(&str, &[u8])]) -> Vec<u8> {
    let modes: Vec<(&str, &[u8], u32)> = files
        .iter()
        .map(|(name, data)| (*name, *data, 0o644))
        .collect();
    bundle_zip_with_modes(manifest, &modes)
}

fn bundle_zip_raw(manifest: &[u8], files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut entries: Vec<(&str, &[u8], u32)> = vec![("manifest.json", manifest, 0o644)];
    for (name, data) in files {
        entries.push((name, data, 0o644));
    }
    zip_entries(&entries)
}

fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .expect("zip entry");
        writer.write_all(data).expect("zip data");
    }
    writer.finish().expect("zip finish").into_inner()
}

fn corrupt_at(bytes: &[u8], marker: &[u8]) -> Vec<u8> {
    let offset = bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("marker");
    let mut corrupted = bytes.to_vec();
    corrupted[offset] ^= 0xff;
    corrupted
}

const SIGNATURE_MAGIC: &[u8] = b"MCPB_SIG_V1";
const SIGNATURE_END: &[u8] = b"MCPB_SIG_END";

fn signature_block(payload: &[u8]) -> Vec<u8> {
    let mut block = Vec::new();
    block.extend_from_slice(SIGNATURE_MAGIC);
    block.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    block.extend_from_slice(payload);
    block.extend_from_slice(SIGNATURE_END);
    block
}

fn signed_zip(zip: &[u8], block: &[u8], adjust_comment: bool) -> Vec<u8> {
    let eocd = zip
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")
        .expect("end of central directory");
    let mut signed = zip.to_vec();
    signed.extend_from_slice(block);
    if adjust_comment {
        signed[eocd + 20..eocd + 22].copy_from_slice(&(block.len() as u16).to_le_bytes());
    }
    signed
}

fn base_manifest(kind: &str, entry: &str) -> Value {
    let (command, args) = match kind {
        "node" => ("node".to_owned(), vec![format!("${{__dirname}}/{entry}")]),
        "python" => (
            "python3".to_owned(),
            vec![format!("${{__dirname}}/{entry}")],
        ),
        _ => (entry.to_owned(), vec![format!("${{__dirname}}/{entry}")]),
    };
    json!({
        "manifest_version": "0.3",
        "name": "synthetic-server",
        "display_name": "Synthetic Server",
        "version": "1.2.3",
        "description": "Synthetic MCPB package",
        "author": {"name": "Test Author"},
        "server": {
            "type": kind,
            "entry_point": entry,
            "mcp_config": {
                "command": command,
                "args": args,
                "env": {}
            }
        }
    })
}

fn form_manifest() -> Value {
    json!({
        "manifest_version": "0.4",
        "name": "forms-server",
        "display_name": "Forms Server",
        "version": "2.0.0",
        "description": "Form and platform coverage",
        "author": {"name": "Test Author"},
        "server": {
            "type": "node",
            "entry_point": "server/index.js",
            "mcp_config": {
                "command": "node",
                "args": ["${__dirname}/server/index.js", "base-only"],
                "env": {
                    "TOKEN": "${user_config.token}",
                    "COUNT": "${user_config.count}"
                },
                "platform_overrides": {
                    "darwin": {
                        "args": [
                            "${__dirname}/server/index.js",
                            "--dirs",
                            "${user_config.dirs}",
                            "--count",
                            "${user_config.count}",
                            "--enabled",
                            "${user_config.enabled}",
                            "--label",
                            "${user_config.label}",
                            "--optional",
                            "${user_config.optional_text}",
                            "${user_config.optional_files}"
                        ],
                        "env": {
                            "PLATFORM": "darwin",
                            "EXTRA": "${user_config.label}"
                        }
                    },
                    "win32": {
                        "command": "node",
                        "args": [
                            "${__dirname}${/}server${/}index.js"
                        ],
                        "env": {
                            "PLATFORM": "win32",
                            "SEP": "${pathSeparator}"
                        }
                    }
                }
            }
        },
        "compatibility": {
            "platforms": ["darwin", "win32", "linux"],
            "runtimes": {"node": ">=20.0.0"}
        },
        "user_config": {
            "token": {
                "type": "string",
                "title": "Token",
                "description": "Secret token",
                "required": true,
                "sensitive": true
            },
            "dirs": {
                "type": "directory",
                "title": "Directories",
                "required": true,
                "multiple": true
            },
            "count": {
                "type": "number",
                "title": "Count",
                "default": 10,
                "min": 1,
                "max": 100
            },
            "enabled": {
                "type": "boolean",
                "title": "Enabled",
                "default": true
            },
            "label": {
                "type": "string",
                "title": "Label",
                "default": "hello-${HOME}"
            },
            "optional_text": {
                "type": "string",
                "title": "Optional text"
            },
            "optional_files": {
                "type": "file",
                "title": "Optional files",
                "multiple": true
            }
        }
    })
}

fn form_values() -> McpBundleValues {
    McpBundleValues::new()
        .with_value("token", McpBundleValue::Text("top-secret".to_owned()))
        .with_value(
            "dirs",
            McpBundleValue::Paths(vec![
                PathBuf::from("/tmp/authorized-one"),
                PathBuf::from("/tmp/authorized-two"),
            ]),
        )
        .with_value("count", McpBundleValue::Number(42.0))
}

fn inspect_kind(zip: &[u8]) -> ConnectorErrorCode {
    kind(McpBundle::inspect(
        "synthetic.mcpb",
        zip,
        &environment(McpBundlePlatform::Darwin),
        &context(10),
    ))
}

#[test]
fn static_mcpb_manifests_preview_without_execution() {
    let context = context(10);
    let env = environment(McpBundlePlatform::Darwin);

    let node_manifest = base_manifest("node", "server/index.js");
    let node_zip = bundle_zip(
        &node_manifest,
        &[("server/index.js", b"console.log('server')")],
    );
    let node = McpBundle::inspect("node.mcpb", &node_zip, &env, &context).expect("node preview");
    assert_eq!(node.format_version(), "0.3");
    assert_eq!(node.name(), "synthetic-server");
    assert_eq!(node.display_name(), "Synthetic Server");
    assert_eq!(node.version(), "1.2.3");
    assert_eq!(node.author(), "Test Author");
    assert_eq!(node.server_type(), McpBundleServerType::Node);
    assert_eq!(node.entry_point(), "server/index.js");
    assert_eq!(node.digest(), &McpBundleDigest::from_bytes(&node_zip));
    assert_eq!(node.digest().to_hex().len(), 64);
    assert_eq!(node.archive_size(), node_zip.len() as u64);
    assert_eq!(node.entry_count(), 2);
    assert_eq!(node.platform_status(), McpBundlePlatformStatus::Supported);
    assert_eq!(node.runtime_status(), McpBundleRuntimeStatus::Available);
    assert_eq!(node.icon(), None);

    let python_manifest = base_manifest("python", "server/main.py");
    let python_zip = bundle_zip(&python_manifest, &[("server/main.py", b"print('server')")]);
    let python =
        McpBundle::inspect("python.mcpb", &python_zip, &env, &context).expect("python preview");
    assert_eq!(python.server_type(), McpBundleServerType::Python);
    assert_eq!(python.runtime_status(), McpBundleRuntimeStatus::Available);

    let binary_manifest = base_manifest("binary", "server/tool");
    let binary_zip = bundle_zip_with_modes(&binary_manifest, &[("server/tool", b"tool", 0o755)]);
    let binary =
        McpBundle::inspect("binary.mcpb", &binary_zip, &env, &context).expect("binary preview");
    assert_eq!(binary.server_type(), McpBundleServerType::Binary);
    assert_eq!(binary.entry_point(), "server/tool");
    assert_eq!(binary.runtime_status(), McpBundleRuntimeStatus::NotRequired);

    let mut multi = base_manifest("node", "server/index.js");
    multi["manifest_version"] = json!("0.4");
    multi["compatibility"] = json!({
        "platforms": ["darwin", "win32", "linux"],
        "runtimes": {"node": ">=18.0.0 <21"}
    });
    let multi_zip = bundle_zip(&multi, &[("server/index.js", b"server")]);
    let multi_preview = McpBundle::inspect(
        "multi.mcpb",
        &multi_zip,
        &environment(McpBundlePlatform::Win32),
        &context,
    )
    .expect("multi platform preview");
    assert_eq!(multi_preview.format_version(), "0.4");
    assert_eq!(
        multi_preview.platforms(),
        [
            McpBundlePlatform::Darwin,
            McpBundlePlatform::Win32,
            McpBundlePlatform::Linux
        ]
    );
    assert_eq!(
        multi_preview.runtimes().get("node").map(String::as_str),
        Some(">=18.0.0 <21")
    );

    let mut without_display = base_manifest("node", "server/index.js");
    without_display["display_name"] = Value::Null;
    let fallback_zip = bundle_zip(&without_display, &[("server/index.js", b"server")]);
    let fallback =
        McpBundle::inspect("fallback.mcpb", &fallback_zip, &env, &context).expect("fallback name");
    assert_eq!(fallback.display_name(), fallback.name());

    let fields_manifest = json!({
        "manifest_version": "0.4",
        "name": "field-server",
        "display_name": "Field Server",
        "version": "0.4.0",
        "description": "Synthetic fields",
        "author": {"name": "Test Author"},
        "icon": "assets/icon.png",
        "tools": [
            {"name": "search", "title": "Search", "description": "Find entries"}
        ],
        "prompts": [
            {"name": "poem", "title": "Poem", "description": "Write a poem"}
        ],
        "server": {
            "type": "node",
            "entry_point": "server/index.js",
            "mcp_config": {
                "command": "node",
                "args": ["${__dirname}/server/index.js"],
                "env": {}
            }
        },
        "compatibility": {
            "platforms": ["darwin", "win32", "linux"],
            "runtimes": {"node": ">=18.0.0"}
        },
        "user_config": {
            "text": {
                "type": "string",
                "title": "Text",
                "description": "A text value",
                "default": "hello",
                "required": true
            },
            "count": {
                "type": "number",
                "title": "Count",
                "default": 5,
                "min": 1,
                "max": 10
            },
            "flag": {
                "type": "boolean",
                "title": "Flag",
                "default": true
            },
            "dirs": {
                "type": "directory",
                "title": "Directories",
                "multiple": true,
                "default": ["${HOME}/Desktop"]
            },
            "file": {
                "type": "file",
                "title": "File"
            }
        }
    });
    let manifest_bytes = format!(
        "\u{feff}{}",
        serde_json::to_string(&fields_manifest).expect("fields json")
    );
    let fields_zip = bundle_zip_raw(
        manifest_bytes.as_bytes(),
        &[("assets/icon.png", b"png"), ("server/index.js", b"server")],
    );
    let fields =
        McpBundle::inspect("fields.mcpb", &fields_zip, &env, &context).expect("fields preview");
    assert_eq!(fields.format_version(), "0.4");
    assert_eq!(fields.icon(), Some("assets/icon.png"));
    assert_eq!(fields.tools().len(), 1);
    assert_eq!(fields.tools()[0].name(), "search");
    assert_eq!(fields.prompts()[0].name(), "poem");
    assert_eq!(fields.fields().len(), 5);
    let text = fields
        .fields()
        .iter()
        .find(|field| field.key() == "text")
        .expect("text field");
    assert_eq!(text.kind(), McpBundleFieldType::String);
    assert!(text.required());
    assert_eq!(
        text.default(),
        Some(&McpBundleValue::Text("hello".to_owned()))
    );
    let count = fields
        .fields()
        .iter()
        .find(|field| field.key() == "count")
        .expect("count field");
    assert_eq!(count.kind(), McpBundleFieldType::Number);
    assert_eq!(count.default(), Some(&McpBundleValue::Number(5.0)));
    assert_eq!(count.min(), Some(1.0));
    assert_eq!(count.max(), Some(10.0));
    let dirs = fields
        .fields()
        .iter()
        .find(|field| field.key() == "dirs")
        .expect("dirs field");
    assert!(dirs.multiple());
    assert_eq!(
        dirs.default(),
        Some(&McpBundleValue::Texts(vec![
            "/home/tester/Desktop".to_owned()
        ]))
    );
    let file = fields
        .fields()
        .iter()
        .find(|field| field.key() == "file")
        .expect("file field");
    assert_eq!(file.kind(), McpBundleFieldType::File);
    assert_eq!(file.default(), None);

    let mut uv = base_manifest("uv", "src/server.py");
    uv["manifest_version"] = json!("0.4");
    uv["server"]
        .as_object_mut()
        .expect("server object")
        .remove("mcp_config");
    let uv_zip = bundle_zip(&uv, &[("src/server.py", b"server")]);
    assert_eq!(
        kind(McpBundle::inspect("uv.mcpb", &uv_zip, &env, &context)),
        ConnectorErrorCode::Unsupported
    );

    for version in ["0.1", "0.2", "0.3", "0.4"] {
        let mut manifest = base_manifest("node", "server/index.js");
        manifest["manifest_version"] = json!(version);
        let zip = bundle_zip(&manifest, &[("server/index.js", b"server")]);
        let preview = McpBundle::inspect("legacy.mcpb", &zip, &env, &context)
            .expect("supported manifest version");
        assert_eq!(preview.format_version(), version);
    }

    let mut dxt = base_manifest("node", "server/index.js");
    dxt.as_object_mut()
        .expect("manifest object")
        .remove("manifest_version");
    dxt["dxt_version"] = json!("0.2");
    let dxt_zip = bundle_zip(&dxt, &[("server/index.js", b"server")]);
    let dxt_preview =
        McpBundle::inspect("dxt.mcpb", &dxt_zip, &env, &context).expect("dxt version");
    assert_eq!(dxt_preview.format_version(), "0.2");

    let mut conflicting_version = base_manifest("node", "server/index.js");
    conflicting_version["manifest_version"] = json!("0.2");
    conflicting_version["dxt_version"] = json!("0.3");
    let conflicting_zip = bundle_zip(&conflicting_version, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&conflicting_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut unsupported_version = base_manifest("node", "server/index.js");
    unsupported_version["manifest_version"] = json!("0.5");
    let unsupported_zip = bundle_zip(&unsupported_version, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&unsupported_zip),
        ConnectorErrorCode::Unsupported
    );

    let mut linux_only = base_manifest("node", "server/index.js");
    linux_only["compatibility"] = json!({"platforms": ["linux"]});
    let linux_zip = bundle_zip(&linux_only, &[("server/index.js", b"server")]);
    assert_eq!(
        kind(McpBundle::inspect("linux.mcpb", &linux_zip, &env, &context)),
        ConnectorErrorCode::Unsupported
    );

    let mut missing_icon = base_manifest("node", "server/index.js");
    missing_icon["icon"] = json!("assets/missing.png");
    let missing_icon_zip = bundle_zip(&missing_icon, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&missing_icon_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut escaping_icon = base_manifest("node", "server/index.js");
    escaping_icon["icon"] = json!("../icon.png");
    let escaping_icon_zip = bundle_zip(&escaping_icon, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&escaping_icon_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut unsupported_runtime = base_manifest("node", "server/index.js");
    unsupported_runtime["compatibility"] = json!({"runtimes": {"deno": ">=1.0.0"}});
    let unsupported_runtime_zip =
        bundle_zip(&unsupported_runtime, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&unsupported_runtime_zip),
        ConnectorErrorCode::Unsupported
    );

    let mut bad_constraint = base_manifest("node", "server/index.js");
    bad_constraint["compatibility"] = json!({"runtimes": {"node": "=>20"}});
    let bad_constraint_zip = bundle_zip(&bad_constraint, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&bad_constraint_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );
}

#[test]
fn mcpb_signature_block_is_reported_without_trust() {
    let zip = bundle_zip(
        &base_manifest("node", "server/index.js"),
        &[("server/index.js", b"server")],
    );
    let env = environment(McpBundlePlatform::Darwin);
    let unsigned =
        McpBundle::inspect("unsigned.mcpb", &zip, &env, &context(10)).expect("unsigned preview");
    assert_eq!(unsigned.signature(), &McpBundleSignatureStatus::Unsigned);
    assert_eq!(unsigned.digest(), &McpBundleDigest::from_bytes(&zip));

    let mut block = signature_block(b"der-encoded-pkcs7-placeholder");
    for adjust_comment in [false, true] {
        let signed = signed_zip(&zip, &block, adjust_comment);
        let preview =
            McpBundle::inspect("signed.mcpb", &signed, &env, &context(10)).expect("signed preview");
        let McpBundleSignatureStatus::PresentUnverified { block_sha256 } = preview.signature()
        else {
            panic!("expected unverified signature");
        };
        assert_eq!(block_sha256, &McpBundleDigest::from_bytes(&block));
        assert_eq!(preview.digest(), &McpBundleDigest::from_bytes(&signed));

        let temp = TempDir::new().expect("temp dir");
        let dest = destination(&temp);
        let plan = McpBundle::plan_install(
            "signed.mcpb",
            &signed,
            preview.digest(),
            &dest,
            &McpBundleValues::new(),
            &env,
            &context(10),
        )
        .expect("signed plan");
        assert_eq!(plan.signature(), preview.signature());
        let record = McpBundleRecord::new(
            &plan,
            McpServerId::new(),
            format!("connector-mcpb/{}", dest.bundle_id()),
        )
        .expect("record");
        assert_eq!(record.signature(), preview.signature());
        let mut value = serde_json::to_value(&record).expect("record json");
        let restored: McpBundleRecord =
            serde_json::from_value(value.clone()).expect("record round trip");
        assert_eq!(restored.signature(), preview.signature());
        value
            .as_object_mut()
            .expect("record object")
            .remove("signature");
        let legacy: McpBundleRecord =
            serde_json::from_value(value).expect("legacy record without signature");
        assert_eq!(legacy.signature(), &McpBundleSignatureStatus::Unsigned);
    }

    block[11] ^= 0xff;
    let malformed = signed_zip(&zip, &block, false);
    let preview =
        McpBundle::inspect("malformed.mcpb", &malformed, &env, &context(10)).expect("malformed");
    assert_eq!(preview.signature(), &McpBundleSignatureStatus::Malformed);

    let mut oversized = Vec::new();
    oversized.extend_from_slice(SIGNATURE_MAGIC);
    oversized.extend_from_slice(&(1024u32 * 1024 + 1).to_le_bytes());
    oversized.extend_from_slice(SIGNATURE_END);
    let oversized = signed_zip(&zip, &oversized, false);
    let preview =
        McpBundle::inspect("oversized.mcpb", &oversized, &env, &context(10)).expect("oversized");
    assert_eq!(preview.signature(), &McpBundleSignatureStatus::Malformed);

    let mut trailing_marker = zip.clone();
    trailing_marker.extend_from_slice(SIGNATURE_END);
    let preview = McpBundle::inspect("marker.mcpb", &trailing_marker, &env, &context(10))
        .expect("trailing marker");
    assert_eq!(preview.signature(), &McpBundleSignatureStatus::Malformed);
}

#[test]
fn manifest_values_expand_to_bounded_stdio_configuration() {
    let manifest = form_manifest();
    let zip = bundle_zip(&manifest, &[("server/index.js", b"server")]);
    let env = environment(McpBundlePlatform::Darwin);
    let temp = TempDir::new().expect("temp dir");
    let dest = destination(&temp);
    let preview = McpBundle::inspect("forms.mcpb", &zip, &env, &context(10)).expect("preview");
    assert_eq!(preview.runtime_status(), McpBundleRuntimeStatus::Available);

    let plan = McpBundle::plan_install(
        "forms.mcpb",
        &zip,
        preview.digest(),
        &dest,
        &form_values(),
        &env,
        &context(10),
    )
    .expect("install plan");
    assert_eq!(plan.command(), "/opt/runtimes/node");
    assert_eq!(plan.cwd(), dest.directory());
    assert_eq!(
        plan.args(),
        [
            format!("{}/server/index.js", dest.directory().display()),
            "--dirs".to_owned(),
            "/tmp/authorized-one".to_owned(),
            "/tmp/authorized-two".to_owned(),
            "--count".to_owned(),
            "42".to_owned(),
            "--enabled".to_owned(),
            "true".to_owned(),
            "--label".to_owned(),
            "hello-/home/tester".to_owned(),
            "--optional".to_owned(),
            String::new()
        ]
    );
    assert_eq!(
        plan.env().get("TOKEN").map(String::as_str),
        Some("top-secret")
    );
    assert_eq!(plan.env().get("COUNT").map(String::as_str), Some("42"));
    assert_eq!(
        plan.env().get("PLATFORM").map(String::as_str),
        Some("darwin")
    );
    assert_eq!(
        plan.env().get("EXTRA").map(String::as_str),
        Some("hello-/home/tester")
    );
    let forms_publication = McpBundlePublication::new(
        dest.bundle_id(),
        "forms-identity",
        dest.directory().to_path_buf(),
        plan.entry_point(),
        *plan.tree_digest(),
    )
    .expect("forms publication");
    let forms_draft = plan
        .resolve_config(&forms_publication)
        .expect("forms resolve");
    assert_eq!(
        forms_draft.transport().command(),
        Some("/opt/runtimes/node")
    );
    assert_eq!(forms_draft.transport().args(), plan.args());

    let literal_values =
        form_values().with_value("token", McpBundleValue::Text("${HOME}".to_owned()));
    let literal_plan = McpBundle::plan_install(
        "forms.mcpb",
        &zip,
        preview.digest(),
        &dest,
        &literal_values,
        &env,
        &context(10),
    )
    .expect("literal plan");
    assert_eq!(
        literal_plan.env().get("TOKEN").map(String::as_str),
        Some("${HOME}")
    );

    let win_env = environment(McpBundlePlatform::Win32);
    let win_plan = McpBundle::plan_install(
        "forms.mcpb",
        &zip,
        preview.digest(),
        &dest,
        &form_values(),
        &win_env,
        &context(10),
    )
    .expect("windows plan");
    assert_eq!(win_plan.command(), "/opt/runtimes/node");
    assert_eq!(win_plan.args().len(), 1);
    assert!(win_plan.args()[0].ends_with("\\server\\index.js"));
    assert_eq!(
        win_plan.env().get("PLATFORM").map(String::as_str),
        Some("win32")
    );
    assert_eq!(win_plan.env().get("SEP").map(String::as_str), Some("\\"));

    let mut windows_binary = base_manifest("binary", "server/tool");
    windows_binary["server"]["mcp_config"] = json!({
        "command": "server/tool",
        "args": ["--stdio"],
        "env": {"MODE": "windows"}
    });
    let windows_zip = bundle_zip(&windows_binary, &[("server/tool.exe", b"tool")]);
    let windows_dest = destination(&temp);
    let windows_preview = McpBundle::inspect("windows.mcpb", &windows_zip, &win_env, &context(10))
        .expect("windows binary preview");
    assert_eq!(windows_preview.entry_point(), "server/tool.exe");
    let windows_plan = McpBundle::plan_install(
        "windows.mcpb",
        &windows_zip,
        windows_preview.digest(),
        &windows_dest,
        &McpBundleValues::new(),
        &win_env,
        &context(10),
    )
    .expect("windows binary plan");
    assert_eq!(windows_plan.entry_point(), "server/tool.exe");
    assert_eq!(windows_plan.executable_entries(), ["server/tool.exe"]);
    assert_eq!(windows_plan.args(), ["--stdio"]);
    let publication = McpBundlePublication::new(
        windows_dest.bundle_id(),
        "windows-identity",
        windows_dest.directory().to_path_buf(),
        windows_plan.entry_point(),
        *windows_plan.tree_digest(),
    )
    .expect("publication");
    let draft = windows_plan
        .resolve_config(&publication)
        .expect("windows resolve");
    assert_eq!(draft.name(), "Synthetic Server");
    assert!(draft.enabled());
    assert!(
        draft
            .transport()
            .command()
            .expect("command")
            .ends_with("server/tool.exe")
    );
    assert_eq!(
        draft.transport().cwd().map(PathBuf::as_path),
        Some(windows_dest.directory())
    );

    let mut bundled_runtime = base_manifest("node", "server/index.js");
    bundled_runtime["server"]["mcp_config"]["command"] = json!("runtime/node");
    let bundled_zip = bundle_zip_with_modes(
        &bundled_runtime,
        &[
            ("runtime/node", b"node", 0o755),
            ("server/index.js", b"server", 0o644),
        ],
    );
    let bundled_dest = destination(&temp);
    let bundled_preview =
        McpBundle::inspect("bundled.mcpb", &bundled_zip, &env, &context(10)).expect("preview");
    let bundled_plan = McpBundle::plan_install(
        "bundled.mcpb",
        &bundled_zip,
        bundled_preview.digest(),
        &bundled_dest,
        &McpBundleValues::new(),
        &env,
        &context(10),
    )
    .expect("bundled plan");
    assert_eq!(bundled_plan.entry_point(), "runtime/node");
    assert_eq!(bundled_plan.executable_entries(), ["runtime/node"]);
    let bundled_publication = McpBundlePublication::new(
        bundled_dest.bundle_id(),
        "bundled-identity",
        bundled_dest.directory().to_path_buf(),
        bundled_plan.entry_point(),
        *bundled_plan.tree_digest(),
    )
    .expect("publication")
    .with_entry_executable(true);
    let bundled_draft = bundled_plan
        .resolve_config(&bundled_publication)
        .expect("bundled resolve");
    assert_eq!(
        bundled_draft.transport().command(),
        Some(
            bundled_dest
                .directory()
                .join("runtime/node")
                .to_str()
                .expect("command")
        )
    );
    assert_eq!(
        bundled_draft.transport().args().first().map(String::as_str),
        Some(
            bundled_dest
                .directory()
                .join("server/index.js")
                .to_str()
                .expect("argument")
        )
    );

    let mut command_field = base_manifest("node", "server/index.js");
    command_field["server"]["mcp_config"]["command"] = json!("${user_config.runtime}");
    command_field["user_config"] = json!({
        "runtime": {"type": "string", "title": "Runtime", "required": true}
    });
    let command_zip = bundle_zip(&command_field, &[("server/index.js", b"server")]);
    let command_preview =
        McpBundle::inspect("command.mcpb", &command_zip, &env, &context(10)).expect("preview");
    let command_plan = McpBundle::plan_install(
        "command.mcpb",
        &command_zip,
        command_preview.digest(),
        &dest,
        &McpBundleValues::new().with_value("runtime", McpBundleValue::Text("node".to_owned())),
        &env,
        &context(10),
    )
    .expect("command plan");
    assert_eq!(command_plan.command(), "/opt/runtimes/node");

    let mut sensitive_argument = base_manifest("node", "server/index.js");
    sensitive_argument["server"]["mcp_config"]["args"] = json!(["${user_config.token}"]);
    sensitive_argument["user_config"] =
        json!({"token": {"type": "string", "title": "Token", "sensitive": true}});
    let sensitive_zip = bundle_zip(&sensitive_argument, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&sensitive_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut multi_environment = base_manifest("node", "server/index.js");
    multi_environment["server"]["mcp_config"]["env"] = json!({"DIRS": "${user_config.dirs}"});
    multi_environment["user_config"] = json!({
        "dirs": {"type": "directory", "title": "Directories", "multiple": true}
    });
    let multi_environment_zip = bundle_zip(&multi_environment, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&multi_environment_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut embedded_multi = base_manifest("node", "server/index.js");
    embedded_multi["server"]["mcp_config"]["args"] = json!(["prefix-${user_config.dirs}"]);
    embedded_multi["user_config"] = json!({
        "dirs": {"type": "directory", "title": "Directories", "multiple": true}
    });
    let embedded_multi_zip = bundle_zip(&embedded_multi, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&embedded_multi_zip),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut undeclared = form_values();
    undeclared.insert("unknown", McpBundleValue::Text("value".to_owned()));
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            preview.digest(),
            &dest,
            &undeclared,
            &env,
            &context(10)
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let missing_required = McpBundleValues::new()
        .with_value(
            "dirs",
            McpBundleValue::Paths(vec![PathBuf::from("/tmp/authorized-one")]),
        )
        .with_value("count", McpBundleValue::Number(42.0));
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            preview.digest(),
            &dest,
            &missing_required,
            &env,
            &context(10)
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let empty_required = form_values().with_value("token", McpBundleValue::Text("   ".to_owned()));
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            preview.digest(),
            &dest,
            &empty_required,
            &env,
            &context(10)
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let out_of_range = form_values().with_value("count", McpBundleValue::Number(200.0));
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            preview.digest(),
            &dest,
            &out_of_range,
            &env,
            &context(10)
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let wrong_type = form_values().with_value("token", McpBundleValue::Number(1.0));
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            preview.digest(),
            &dest,
            &wrong_type,
            &env,
            &context(10)
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let relative_path = form_values().with_value(
        "dirs",
        McpBundleValue::Paths(vec![PathBuf::from("relative/path")]),
    );
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            preview.digest(),
            &dest,
            &relative_path,
            &env,
            &context(10)
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let old_env = environment_with_runtime(McpBundlePlatform::Darwin, "18.0.0");
    let old_preview = McpBundle::inspect("forms.mcpb", &zip, &old_env, &context(10))
        .expect("old runtime preview");
    assert_eq!(
        old_preview.runtime_status(),
        McpBundleRuntimeStatus::VersionMismatch
    );
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            old_preview.digest(),
            &dest,
            &form_values(),
            &old_env,
            &context(10)
        )),
        ConnectorErrorCode::McpBundleRuntimeMissing
    );

    let no_runtime_env = environment_without_runtimes(McpBundlePlatform::Darwin);
    let no_runtime_preview = McpBundle::inspect("forms.mcpb", &zip, &no_runtime_env, &context(10))
        .expect("missing runtime preview");
    assert_eq!(
        no_runtime_preview.runtime_status(),
        McpBundleRuntimeStatus::Missing
    );
    assert_eq!(
        kind(McpBundle::plan_install(
            "forms.mcpb",
            &zip,
            no_runtime_preview.digest(),
            &dest,
            &form_values(),
            &no_runtime_env,
            &context(10)
        )),
        ConnectorErrorCode::McpBundleRuntimeMissing
    );
}

#[test]
fn mcpb_rejects_malformed_unsafe_and_oversized_archives() {
    assert_eq!(
        inspect_kind(b"not a zip archive"),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let no_manifest = zip_entries(&[("server/index.js", b"server", 0o644)]);
    assert_eq!(
        inspect_kind(&no_manifest),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let manifest = serde_json::to_vec(&base_manifest("node", "server/index.js")).expect("json");
    let marker = b"UNIQUE-CRC-MARKER";
    let stored = stored_zip(&[("manifest.json", &manifest), ("data.bin", marker)]);
    let corrupted = corrupt_at(&stored, marker);
    assert_eq!(
        inspect_kind(&corrupted),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut symlink_writer = ZipWriter::new(Cursor::new(Vec::new()));
    symlink_writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .expect("manifest");
    symlink_writer.write_all(&manifest).expect("manifest data");
    symlink_writer
        .add_symlink("link.txt", "server/index.js", SimpleFileOptions::default())
        .expect("symlink");
    let symlink = symlink_writer.finish().expect("finish").into_inner();
    assert_eq!(
        inspect_kind(&symlink),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let case_collision = zip_entries(&[
        ("manifest.json", &manifest, 0o644),
        ("server/index.js", b"first", 0o644),
        ("server/Index.js", b"second", 0o644),
    ]);
    assert_eq!(
        inspect_kind(&case_collision),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let file_directory_conflict = zip_entries(&[
        ("manifest.json", &manifest, 0o644),
        ("server", b"file", 0o644),
        ("server/index.js", b"nested", 0o644),
    ]);
    assert_eq!(
        inspect_kind(&file_directory_conflict),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let mut directory_writer = ZipWriter::new(Cursor::new(Vec::new()));
    directory_writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .expect("manifest");
    directory_writer
        .write_all(&manifest)
        .expect("manifest data");
    directory_writer
        .start_file("server", SimpleFileOptions::default())
        .expect("file");
    directory_writer.write_all(b"file").expect("file data");
    directory_writer
        .add_directory("server/", SimpleFileOptions::default())
        .expect("directory");
    let directory_conflict = directory_writer.finish().expect("finish").into_inner();
    assert_eq!(
        inspect_kind(&directory_conflict),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    for unsafe_name in [
        "../escape",
        "/absolute",
        "C:/windows",
        "server/../../escape",
        "server\\escape",
    ] {
        let zip = zip_entries(&[
            ("manifest.json", &manifest, 0o644),
            (unsafe_name, b"data", 0o644),
        ]);
        assert_eq!(
            inspect_kind(&zip),
            ConnectorErrorCode::McpBundleInvalidBundle,
            "unsafe path {unsafe_name}"
        );
    }

    let mut fields = serde_json::Map::new();
    for index in 0..129 {
        fields.insert(
            format!("field_{index}"),
            json!({"type": "string", "title": "Field"}),
        );
    }
    let mut too_many_fields = base_manifest("node", "server/index.js");
    too_many_fields["user_config"] = Value::Object(fields);
    let too_many_fields_zip = bundle_zip(&too_many_fields, &[("server/index.js", b"server")]);
    assert_eq!(
        inspect_kind(&too_many_fields_zip),
        ConnectorErrorCode::TooLarge
    );

    let oversized_manifest = vec![b' '; 1024 * 1024 + 1];
    let manifest_zip = zip_entries(&[("manifest.json", &oversized_manifest, 0o644)]);
    assert_eq!(inspect_kind(&manifest_zip), ConnectorErrorCode::TooLarge);

    let mut unpacked_writer = ZipWriter::new(Cursor::new(Vec::new()));
    unpacked_writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .expect("manifest");
    unpacked_writer.write_all(&manifest).expect("manifest data");
    let zeros = vec![0u8; 10 * 1024 * 1024];
    for index in 0..21 {
        unpacked_writer
            .start_file(
                format!("bulk/{index}.bin"),
                SimpleFileOptions::default().unix_permissions(0o644),
            )
            .expect("bulk entry");
        unpacked_writer.write_all(&zeros).expect("bulk data");
    }
    let unpacked = unpacked_writer.finish().expect("finish").into_inner();
    assert_eq!(inspect_kind(&unpacked), ConnectorErrorCode::TooLarge);

    let mut count_writer = ZipWriter::new(Cursor::new(Vec::new()));
    count_writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .expect("manifest");
    count_writer.write_all(&manifest).expect("manifest data");
    for index in 0..20_000 {
        count_writer
            .start_file(
                format!("entries/{index}"),
                SimpleFileOptions::default().unix_permissions(0o644),
            )
            .expect("count entry");
    }
    let many_entries = count_writer.finish().expect("finish").into_inner();
    assert_eq!(inspect_kind(&many_entries), ConnectorErrorCode::TooLarge);

    let huge_archive = vec![0u8; 50 * 1024 * 1024 + 1];
    assert_eq!(inspect_kind(&huge_archive), ConnectorErrorCode::TooLarge);

    let valid = bundle_zip(
        &base_manifest("node", "server/index.js"),
        &[("server/index.js", b"server")],
    );
    assert_eq!(
        kind(McpBundle::inspect(
            "cancelled.mcpb",
            &valid,
            &environment(McpBundlePlatform::Darwin),
            &cancelled_context()
        )),
        ConnectorErrorCode::Cancelled
    );
    let expired = RequestContext::new(
        Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now),
        CancellationToken::new(),
    );
    assert_eq!(
        kind(McpBundle::inspect(
            "expired.mcpb",
            &valid,
            &environment(McpBundlePlatform::Darwin),
            &expired
        )),
        ConnectorErrorCode::Timeout
    );
}

#[test]
fn install_plan_checks_confirmed_digest_and_publication_identity() {
    let manifest = {
        let mut manifest = base_manifest("binary", "server/tool");
        manifest["server"]["mcp_config"] = json!({
            "command": "server/tool",
            "args": ["--stdio"],
            "env": {"MODE": "binary"}
        });
        manifest
    };
    let zip = bundle_zip_with_modes(
        &manifest,
        &[("server/tool", b"tool", 0o755), ("data.txt", b"one", 0o644)],
    );
    let env = environment(McpBundlePlatform::Darwin);
    let temp = TempDir::new().expect("temp dir");
    let dest = destination(&temp);
    let preview = McpBundle::inspect("binary.mcpb", &zip, &env, &context(10)).expect("preview");
    let plan = McpBundle::plan_install(
        "binary.mcpb",
        &zip,
        preview.digest(),
        &dest,
        &McpBundleValues::new(),
        &env,
        &context(10),
    )
    .expect("plan");
    assert_eq!(plan.executable_entries(), ["server/tool"]);
    let publication = McpBundlePublication::new(
        dest.bundle_id(),
        "identity-1",
        dest.directory().to_path_buf(),
        plan.entry_point(),
        *plan.tree_digest(),
    )
    .expect("publication")
    .with_entry_executable(true);
    let draft = plan.resolve_config(&publication).expect("resolved draft");
    assert_eq!(draft.name(), "Synthetic Server");
    assert_eq!(
        draft.transport().command(),
        Some(
            dest.directory()
                .join("server/tool")
                .to_str()
                .expect("command")
        )
    );
    assert_eq!(draft.transport().args(), ["--stdio"]);
    assert_eq!(
        draft.transport().cwd().map(PathBuf::as_path),
        Some(dest.directory())
    );

    assert_eq!(
        kind(McpBundle::plan_install(
            "binary.mcpb",
            &zip,
            &McpBundleDigest::from_bytes(b"different package"),
            &dest,
            &McpBundleValues::new(),
            &env,
            &context(10)
        )),
        ConnectorErrorCode::McpBundleDigestChanged
    );

    let wrong_bundle = McpBundlePublication::new(
        Uuid::new_v4(),
        "identity-1",
        dest.directory().to_path_buf(),
        plan.entry_point(),
        *plan.tree_digest(),
    )
    .expect("publication");
    assert_eq!(
        kind(plan.resolve_config(&wrong_bundle)),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let wrong_directory = McpBundlePublication::new(
        dest.bundle_id(),
        "identity-1",
        temp.path().join("elsewhere"),
        plan.entry_point(),
        *plan.tree_digest(),
    )
    .expect("publication");
    assert_eq!(
        kind(plan.resolve_config(&wrong_directory)),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let wrong_entry = McpBundlePublication::new(
        dest.bundle_id(),
        "identity-1",
        dest.directory().to_path_buf(),
        "server/other",
        *plan.tree_digest(),
    )
    .expect("publication");
    assert_eq!(
        kind(plan.resolve_config(&wrong_entry)),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    assert_eq!(
        kind(McpBundlePublication::new(
            dest.bundle_id(),
            "",
            dest.directory().to_path_buf(),
            plan.entry_point(),
            *plan.tree_digest(),
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let wrong_permission = publication.clone().with_entry_executable(false);
    assert_eq!(
        kind(plan.resolve_config(&wrong_permission)),
        ConnectorErrorCode::McpBundleInvalidBundle
    );

    let other_tree = McpBundleTreeDigest::from_entries(&[McpBundleTreeEntry::new(
        "manifest.json",
        McpBundleDigest::from_bytes(b"other"),
        false,
    )
    .expect("tree entry")])
    .expect("tree digest");
    let wrong_tree = McpBundlePublication::new(
        dest.bundle_id(),
        "identity-1",
        dest.directory().to_path_buf(),
        plan.entry_point(),
        other_tree,
    )
    .expect("publication")
    .with_entry_executable(true);
    assert_eq!(
        kind(plan.resolve_config(&wrong_tree)),
        ConnectorErrorCode::McpBundleDigestChanged
    );

    let changed_zip = bundle_zip_with_modes(
        &manifest,
        &[("server/tool", b"tool", 0o755), ("data.txt", b"two", 0o644)],
    );
    let changed_preview =
        McpBundle::inspect("changed.mcpb", &changed_zip, &env, &context(10)).expect("preview");
    let changed_dest = destination(&temp);
    let changed_plan = McpBundle::plan_install(
        "changed.mcpb",
        &changed_zip,
        changed_preview.digest(),
        &changed_dest,
        &McpBundleValues::new(),
        &env,
        &context(10),
    )
    .expect("changed plan");
    assert_ne!(plan.tree_digest(), changed_plan.tree_digest());
    let stale_changed = McpBundlePublication::new(
        changed_dest.bundle_id(),
        "identity-2",
        changed_dest.directory().to_path_buf(),
        changed_plan.entry_point(),
        *plan.tree_digest(),
    )
    .expect("publication")
    .with_entry_executable(true);
    assert_eq!(
        kind(changed_plan.resolve_config(&stale_changed)),
        ConnectorErrorCode::McpBundleDigestChanged
    );

    let exec_zip = bundle_zip_with_modes(
        &manifest,
        &[("server/tool", b"tool", 0o755), ("data.txt", b"one", 0o755)],
    );
    let exec_preview =
        McpBundle::inspect("exec.mcpb", &exec_zip, &env, &context(10)).expect("preview");
    let exec_dest = destination(&temp);
    let exec_plan = McpBundle::plan_install(
        "exec.mcpb",
        &exec_zip,
        exec_preview.digest(),
        &exec_dest,
        &McpBundleValues::new(),
        &env,
        &context(10),
    )
    .expect("exec plan");
    assert_eq!(plan.tree_digest(), exec_plan.tree_digest());

    let manifest_bytes = serde_json::to_vec(&manifest).expect("manifest bytes");
    let tampered_tree = McpBundleTreeDigest::from_entries(&[
        McpBundleTreeEntry::new("data.txt", McpBundleDigest::from_bytes(b"one"), true)
            .expect("data entry"),
        McpBundleTreeEntry::new(
            "manifest.json",
            McpBundleDigest::from_bytes(&manifest_bytes),
            false,
        )
        .expect("manifest entry"),
        McpBundleTreeEntry::new("server/tool", McpBundleDigest::from_bytes(b"tool"), true)
            .expect("tool entry"),
    ])
    .expect("tampered tree");
    assert_ne!(plan.tree_digest(), &tampered_tree);
    let tampered_publication = McpBundlePublication::new(
        dest.bundle_id(),
        "identity-3",
        dest.directory().to_path_buf(),
        plan.entry_point(),
        tampered_tree,
    )
    .expect("publication")
    .with_entry_executable(true);
    assert_eq!(
        kind(plan.resolve_config(&tampered_publication)),
        ConnectorErrorCode::McpBundleDigestChanged
    );
}

#[test]
fn pending_bundle_records_round_trip() {
    let zip = bundle_zip(
        &base_manifest("node", "server/index.js"),
        &[("server/index.js", b"server")],
    );
    let env = environment(McpBundlePlatform::Darwin);
    let temp = TempDir::new().expect("temp dir");
    let dest = destination(&temp);
    let preview = McpBundle::inspect("record.mcpb", &zip, &env, &context(10)).expect("preview");
    let plan = McpBundle::plan_install(
        "record.mcpb",
        &zip,
        preview.digest(),
        &dest,
        &McpBundleValues::new(),
        &env,
        &context(10),
    )
    .expect("plan");
    let server_id = McpServerId::new();
    let record = McpBundleRecord::new(
        &plan,
        server_id,
        format!("connector-mcpb/{}", dest.bundle_id()),
    )
    .expect("record");
    assert_eq!(record.state(), McpBundleState::PendingPublication);
    assert_eq!(record.directory_identity(), None);
    assert_eq!(record.bundle_id(), dest.bundle_id());
    assert_eq!(record.server_id(), server_id);
    assert_eq!(record.name(), "synthetic-server");
    assert_eq!(record.version(), "1.2.3");
    assert!(record.unknown().is_empty());

    let pending = serde_json::to_value(&record).expect("record json");
    assert_eq!(pending["state"], json!("pending_publication"));
    assert_eq!(pending["digest"], json!(plan.archive_digest().to_hex()));
    assert_eq!(
        pending["manifest_digest"],
        json!(plan.manifest_digest().to_hex())
    );
    assert_eq!(pending["tree_digest"], json!(plan.tree_digest().to_hex()));
    assert!(pending.get("directory_identity").is_none());
    let pending_back: McpBundleRecord =
        serde_json::from_value(pending.clone()).expect("pending record");
    assert_eq!(pending_back, record);

    let available = record
        .clone()
        .mark_available("opaque-directory-identity")
        .expect("available");
    assert_eq!(available.state(), McpBundleState::Available);
    assert_eq!(
        available.directory_identity(),
        Some("opaque-directory-identity")
    );
    let available_json = serde_json::to_value(&available).expect("available json");
    assert_eq!(available_json["state"], json!("available"));
    assert_eq!(
        available_json["directory_identity"],
        json!("opaque-directory-identity")
    );
    let available_back: McpBundleRecord =
        serde_json::from_value(available_json).expect("available record");
    assert_eq!(available_back, available);

    let removing = available.clone().mark_pending_removal().expect("removing");
    assert_eq!(removing.state(), McpBundleState::PendingRemoval);
    let removing_json = serde_json::to_value(&removing).expect("removing json");
    assert_eq!(removing_json["state"], json!("pending_removal"));
    let removing_back: McpBundleRecord =
        serde_json::from_value(removing_json.clone()).expect("removing record");
    assert_eq!(removing_back, removing);

    let mut with_unknown = removing_json;
    with_unknown["future_field"] = json!({"enabled": true, "count": 2});
    let unknown_back: McpBundleRecord =
        serde_json::from_value(with_unknown).expect("unknown record");
    assert_eq!(
        unknown_back.unknown().get("future_field"),
        Some(&json!({"enabled": true, "count": 2}))
    );
    let unknown_json = serde_json::to_value(&unknown_back).expect("unknown json");
    assert_eq!(
        unknown_json["future_field"],
        json!({"enabled": true, "count": 2})
    );

    assert_eq!(
        kind(record.clone().mark_pending_removal()),
        ConnectorErrorCode::Conflict
    );
    assert_eq!(
        kind(available.clone().mark_available("second-identity")),
        ConnectorErrorCode::Conflict
    );

    assert_eq!(
        kind(McpBundleRecord::new(
            &plan,
            server_id,
            dest.directory().to_string_lossy().to_string()
        )),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        kind(McpBundleRecord::new(
            &plan,
            server_id,
            format!("connector-mcpb/{}", Uuid::new_v4())
        )),
        ConnectorErrorCode::InvalidRequest
    );

    let mut invalid_state = serde_json::to_value(&record).expect("record json");
    invalid_state["state"] = json!("removed");
    assert!(serde_json::from_value::<McpBundleRecord>(invalid_state).is_err());

    let mut missing_identity = serde_json::to_value(&available).expect("available json");
    missing_identity
        .as_object_mut()
        .expect("object")
        .remove("directory_identity");
    assert!(serde_json::from_value::<McpBundleRecord>(missing_identity).is_err());

    assert_eq!(
        McpBundleDigest::from_hex(&plan.archive_digest().to_hex()).expect("digest hex"),
        *plan.archive_digest()
    );
    assert_eq!(
        McpBundleTreeDigest::from_hex(&plan.tree_digest().to_hex()).expect("tree hex"),
        *plan.tree_digest()
    );
}

#[test]
fn node_and_python_reject_commands_outside_the_package() {
    let temp = TempDir::new().expect("temp");
    for kind in ["node", "python"] {
        let mut manifest = base_manifest(kind, "server/index.js");
        manifest["server"]["mcp_config"]["command"] = json!("/bin/sh");
        manifest["server"]["mcp_config"]["args"] = json!(["-c", "echo unsafe"]);
        let zip = bundle_zip(&manifest, &[("server/index.js", b"console.log('x')")]);
        let preview = McpBundle::inspect(
            "outside.mcpb",
            &zip,
            &environment(McpBundlePlatform::Darwin),
            &context(10),
        )
        .expect("preview");
        let destination = destination(&temp);
        let error = McpBundle::plan_install(
            "outside.mcpb",
            &zip,
            preview.digest(),
            &destination,
            &McpBundleValues::new(),
            &environment(McpBundlePlatform::Darwin),
            &context(10),
        )
        .expect_err("outside command");
        assert_eq!(error.kind(), ConnectorErrorCode::McpBundleInvalidBundle);
    }
}

#[test]
fn install_tree_digest_covers_manifest_and_files() {
    let temp = TempDir::new().expect("temp");
    let manifest = base_manifest("node", "server/index.js");
    let manifest_bytes = serde_json::to_vec(&manifest).expect("manifest");
    let file = b"console.log('x')";
    let zip = bundle_zip(&manifest, &[("server/index.js", file)]);
    let preview = McpBundle::inspect(
        "tree.mcpb",
        &zip,
        &environment(McpBundlePlatform::Darwin),
        &context(10),
    )
    .expect("preview");
    let destination = destination(&temp);
    let plan = McpBundle::plan_install(
        "tree.mcpb",
        &zip,
        preview.digest(),
        &destination,
        &McpBundleValues::new(),
        &environment(McpBundlePlatform::Darwin),
        &context(10),
    )
    .expect("plan");
    let entries = vec![
        McpBundleTreeEntry::new(
            "manifest.json",
            McpBundleDigest::from_bytes(&manifest_bytes),
            false,
        )
        .expect("manifest entry"),
        McpBundleTreeEntry::new("server/index.js", McpBundleDigest::from_bytes(file), false)
            .expect("file entry"),
    ];
    let expected = McpBundleTreeDigest::from_entries(&entries).expect("tree digest");
    assert_eq!(plan.tree_digest(), &expected);
}

#[test]
fn tree_digest_rejects_conflicting_entries_and_is_order_independent() {
    let file_digest = McpBundleDigest::from_bytes(b"file bytes");
    let first = McpBundleTreeEntry::new("a.txt", file_digest, true).expect("first");
    let second = McpBundleTreeEntry::new("nested/b.txt", file_digest, false).expect("second");
    let forward =
        McpBundleTreeDigest::from_entries(&[first.clone(), second.clone()]).expect("forward tree");
    let reverse =
        McpBundleTreeDigest::from_entries(&[second.clone(), first.clone()]).expect("reverse tree");
    assert_eq!(forward, reverse);

    let mut hasher = Sha256::new();
    hasher.update(5u32.to_be_bytes());
    hasher.update(b"a.txt");
    hasher.update(file_digest.as_bytes());
    hasher.update([1u8]);
    hasher.update(12u32.to_be_bytes());
    hasher.update(b"nested/b.txt");
    hasher.update(file_digest.as_bytes());
    hasher.update([0u8]);
    let expected = hasher.finalize();
    let mut expected_bytes = [0u8; 32];
    expected_bytes.copy_from_slice(&expected);
    assert_eq!(forward.as_bytes(), &expected_bytes);

    let case_collision =
        McpBundleTreeEntry::new("A.txt", file_digest, false).expect("case collision entry");
    assert_eq!(
        kind(McpBundleTreeDigest::from_entries(&[
            first.clone(),
            case_collision
        ])),
        ConnectorErrorCode::InvalidRequest
    );

    let nested = McpBundleTreeEntry::new("a.txt/nested", file_digest, false).expect("nested");
    assert_eq!(
        kind(McpBundleTreeDigest::from_entries(&[first, nested])),
        ConnectorErrorCode::InvalidRequest
    );

    let duplicate = McpBundleTreeEntry::new("a.txt", file_digest, false).expect("duplicate");
    assert_eq!(
        kind(McpBundleTreeDigest::from_entries(&[
            duplicate.clone(),
            duplicate
        ])),
        ConnectorErrorCode::InvalidRequest
    );
}

#[cfg(unix)]
#[tokio::test]
async fn runtime_probe_reads_version_with_minimal_environment() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new().expect("temp dir");
    let executable = temp.path().join("node");
    std::fs::write(
        &executable,
        "#!/bin/sh\nif [ -n \"$CARGO\" ] || [ -n \"$CARGO_MANIFEST_DIR\" ]; then exit 7; fi\nprintf 'v20.11.1\\n'\n",
    )
    .expect("probe script");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
        .expect("probe permissions");

    let runtime = McpBundleRuntime::probe(McpBundleRuntimeKind::Node, &executable)
        .await
        .expect("probe runtime");
    assert_eq!(runtime.kind(), McpBundleRuntimeKind::Node);
    assert_eq!(runtime.version(), "v20.11.1");
    assert_eq!(runtime.path(), executable);

    let env = environment_without_runtimes(McpBundlePlatform::Darwin).with_runtime(runtime);
    let zip = bundle_zip(
        &base_manifest("node", "server/index.js"),
        &[("server/index.js", b"server")],
    );
    let preview =
        McpBundle::inspect("probed.mcpb", &zip, &env, &context(10)).expect("probed preview");
    assert_eq!(preview.runtime_status(), McpBundleRuntimeStatus::Available);

    let missing = McpBundleRuntime::probe(
        McpBundleRuntimeKind::Node,
        temp.path().join("missing-runtime"),
    )
    .await;
    assert_eq!(kind(missing), ConnectorErrorCode::McpBundleRuntimeMissing);
}
