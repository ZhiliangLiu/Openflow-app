use app::test_support::TestAppHarness;

#[test]
fn real_app_starts_and_lists_projects() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let harness = runtime.block_on(TestAppHarness::start()).expect("harness");
    let handle = harness.handle();
    let projects = runtime
        .block_on(handle.list_projects())
        .expect("list projects");
    assert!(projects.is_empty());
    runtime.block_on(harness.shutdown()).expect("shutdown");
}
