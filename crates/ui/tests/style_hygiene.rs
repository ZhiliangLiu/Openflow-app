use std::fs;
use std::path::Path;

fn visit(path: &Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(path).expect("read dir") {
        let entry = entry.expect("entry");
        let path = entry.path();
        if path.is_dir() {
            visit(&path, files);
        } else if path.extension().and_then(|value| value.to_str()) == Some("rs") {
            files.push(path);
        }
    }
}

const COLOR_DATA_FILES: [&str; 1] = ["preferences.rs"];

fn contains_hex_color_literal(line: &str) -> bool {
    line.match_indices("\"#").any(|(index, _)| {
        let rest = &line[index + 2..];
        let digits = rest
            .chars()
            .take_while(|character| character.is_ascii_hexdigit())
            .count();
        matches!(digits, 3 | 6 | 8) && rest[digits..].starts_with('"')
    })
}

#[test]
fn hex_color_literal_detection() {
    assert!(contains_hex_color_literal(r##"let color = "#5b8cff";"##));
    assert!(!contains_hex_color_literal(r##"let id = "#section";"##));
}

#[test]
fn source_hygiene() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    visit(&root, &mut files);
    for path in files {
        assert_ne!(
            path.file_name().and_then(|name| name.to_str()),
            Some("mod.rs")
        );
        let text = fs::read_to_string(&path).expect("read source");
        let color_data = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| COLOR_DATA_FILES.contains(&name));
        for line in text.lines() {
            let trimmed = line.trim_start();
            assert!(!trimmed.starts_with("//"), "comment in {:?}", path);
            assert!(!trimmed.starts_with("/*"), "block comment in {:?}", path);
            assert!(!line.contains("std::fs"), "std::fs in {:?}", path);
            assert!(!line.contains("println!"), "println in {:?}", path);
            assert!(!line.contains("eprintln!"), "eprintln in {:?}", path);
            assert!(!line.contains("dbg!"), "dbg in {:?}", path);
            assert!(!line.contains("rgb("), "rgb literal in {:?}", path);
            assert!(!line.contains("rgba("), "rgba literal in {:?}", path);
            assert!(!line.contains("hsla("), "hsla literal in {:?}", path);
            if !color_data {
                assert!(!line.contains("::rgb"), "rgb constructor in {:?}", path);
                assert!(
                    !contains_hex_color_literal(line),
                    "hex color literal in {:?}: {line}",
                    path
                );
            }
        }
    }
}
