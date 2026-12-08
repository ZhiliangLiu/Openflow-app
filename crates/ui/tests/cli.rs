use ui::cli::CliArgs;

#[test]
fn parses_flags_and_protocol_urls() {
    let args = CliArgs::parse_from([
        "--data-dir",
        "/tmp/data",
        "--workspace",
        "/tmp/project",
        "--log-level",
        "debug",
        "openflow://install?type=node",
    ])
    .expect("valid");
    assert_eq!(
        args.data_dir.as_deref(),
        Some(std::path::Path::new("/tmp/data"))
    );
    assert_eq!(
        args.workspace.as_deref(),
        Some(std::path::Path::new("/tmp/project"))
    );
    assert_eq!(args.log_level.as_deref(), Some("debug"));
    assert_eq!(args.protocol_urls.len(), 1);
}

#[test]
fn rejects_unknown_and_duplicate_flags() {
    assert!(CliArgs::parse_from(["--unknown"]).is_err());
    assert!(CliArgs::parse_from(["--workspace", "/a", "--workspace", "/b"]).is_err());
}
