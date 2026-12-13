pub mod zip_builder;

pub use zip_builder::{Entry, ZipBuilder};

pub const COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0";
pub const CORE_MODULE: &[u8] = b"\0asm\x01\0\0\0";

pub const INTERACTIVE_MANIFEST: &str = r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[contributions]
settings_page = true

[config.fields.compact]
type = "boolean"
default = false
"#;

pub const MEDIA_MANIFEST: &str = r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[contributions]
[[contributions.media_providers]]
id = "example-media"
"#;

pub const EN_LOCALE: &str = r#"{"actions.caption":"Caption image","example.running":"Running"}"#;
pub const ZH_LOCALE: &str = r#"{"actions.caption":"为图像添加说明"}"#;

pub fn interactive_entries() -> Vec<Entry> {
    vec![
        Entry::stored("plugin.toml", INTERACTIVE_MANIFEST),
        Entry::stored("plugin.wasm", COMPONENT),
        Entry::stored("i18n/en.json", EN_LOCALE),
        Entry::stored("i18n/zh-CN.json", ZH_LOCALE),
        Entry::stored("assets/logo.bin", b"logo"),
        Entry::stored("assets/nested/note.txt", b"note"),
    ]
}

pub fn media_entries() -> Vec<Entry> {
    vec![
        Entry::stored("plugin.toml", MEDIA_MANIFEST),
        Entry::stored("plugin.wasm", COMPONENT),
        Entry::stored("i18n/en.json", EN_LOCALE),
    ]
}

pub fn interactive_package() -> Vec<u8> {
    ZipBuilder::new()
        .with_entries(interactive_entries())
        .build()
}

pub fn media_package() -> Vec<u8> {
    ZipBuilder::new().with_entries(media_entries()).build()
}

pub fn package_with(entries: impl IntoIterator<Item = Entry>) -> Vec<u8> {
    ZipBuilder::new().with_entries(entries).build()
}
