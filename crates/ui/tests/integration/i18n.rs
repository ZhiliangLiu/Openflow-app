use std::fs;
use std::path::Path;

#[test]
fn locale_files_have_matching_keys() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    let mut files = 0;
    for entry in fs::read_dir(&directory).expect("locales") {
        let entry = entry.expect("entry");
        if entry.path().extension().and_then(|value| value.to_str()) != Some("yml") {
            continue;
        }
        files += 1;
        let text = fs::read_to_string(entry.path()).expect("read locale");
        let mut keys = Vec::new();
        let mut en = 0;
        let mut zh = 0;
        for line in text.lines() {
            if !line.starts_with(' ') && line.ends_with(':') {
                keys.push(line.to_owned());
            }
            if line.trim_start().starts_with("en:") {
                en += 1;
            }
            if line.trim_start().starts_with("zh-CN:") {
                zh += 1;
            }
            assert!(
                !line.replace("@{...}", "").contains("..."),
                "three-dot ellipsis in {:?}",
                entry.path()
            );
        }
        assert_eq!(en, keys.len(), "missing en in {:?}", entry.path());
        assert_eq!(zh, keys.len(), "missing zh-CN in {:?}", entry.path());
    }
    assert!(files >= 21);
}

#[test]
fn known_keys_exist_in_both_locales() {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let english = ui::i18n::localize_key("shell.sidebar.home");
    ui::i18n::apply_locale(ui::i18n::LocalePreference::ZhCn, None);
    let chinese = ui::i18n::localize_key("shell.sidebar.home");
    assert_eq!(english, "Home");
    assert_eq!(chinese, "首页");
}
