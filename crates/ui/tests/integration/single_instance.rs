use std::time::Duration;

use ui::cli::CliArgs;

#[test]
fn second_launch_forwards_workspace_and_protocol_links() {
    let temp = tempfile::tempdir().expect("temp");
    let workspace = temp.path().join("project");
    let args = CliArgs {
        data_dir: Some(temp.path().join("data")),
        workspace: Some(workspace.clone()),
        log_level: None,
        protocol_urls: vec!["openflow://install?type=node".to_owned()],
    };
    let mut first = ui::shell::single_instance::acquire(&args)
        .expect("first instance")
        .expect("primary");
    let second = ui::shell::single_instance::acquire(&args).expect("second instance");
    assert!(second.is_none());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let request = runtime
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(2), first.receiver.recv()).await
        })
        .expect("forwarded request")
        .expect("request body");
    assert_eq!(request.workspace, Some(workspace));
    assert_eq!(
        request.protocol_urls,
        vec!["openflow://install?type=node".to_owned()]
    );
}
