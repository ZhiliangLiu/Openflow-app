use crate::common;

use app::{TextReplaceExpectedMatch, TextReplaceFile, TextReplaceRequest, TextSearchRequest};

#[tokio::test]
async fn text_search_and_replace_are_literal_and_revision_bound() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "project").await;
    std::fs::create_dir_all(project.join(".agent")).expect("agent");
    std::fs::write(project.join(".agent/hidden.txt"), b"hello hidden").expect("hidden");
    std::fs::write(project.join("image.png"), b"hello").expect("binary");
    std::fs::write(project.join("notes.md"), b"Hello hello\nsecond hello").expect("notes");
    std::fs::write(project.join("regex.txt"), b".*+?[]() hello").expect("regex");

    let report = handle
        .search_project_text(TextSearchRequest::new("hello"))
        .expect("search")
        .result()
        .await
        .expect("report");
    assert_eq!(report.files().len(), 2);
    assert_eq!(report.total_matches(), 4);
    assert!(report.skipped_binary() >= 1);
    assert!(
        !report
            .files()
            .iter()
            .any(|file| file.path().as_str().starts_with(".agent"))
    );

    let file = report
        .files()
        .iter()
        .find(|file| file.path().as_str() == "notes.md")
        .expect("notes file");
    let ranges = file
        .matches()
        .iter()
        .map(|item| {
            TextReplaceExpectedMatch::new(
                item.match_range(),
                &"Hello hello\nsecond hello"[item.match_range()],
            )
        })
        .collect::<Vec<_>>();
    let replace = TextReplaceRequest::new(
        "hello",
        "hi",
        vec![TextReplaceFile::new(
            common::path("notes.md"),
            file.revision().clone(),
            ranges,
        )],
    );
    let replaced = handle
        .replace_project_text(replace)
        .expect("replace")
        .result()
        .await
        .expect("replace report");
    assert_eq!(replaced.replaced_files(), 1);
    assert_eq!(
        std::fs::read(project.join("notes.md")).expect("read"),
        b"hi hi\nsecond hi"
    );

    let report = handle
        .search_project_text(TextSearchRequest::new(".*+?[]()"))
        .expect("regex literal")
        .result()
        .await
        .expect("report");
    assert_eq!(report.total_matches(), 1);
    app.shutdown().await.expect("shutdown");
}
