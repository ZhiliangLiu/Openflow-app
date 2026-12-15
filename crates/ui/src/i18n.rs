use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::{Mutex, MutexGuard};

use app::{AppError, ParamValue, StageCode};
use serde_json::Value;

use crate::design::toast::Toast;

static LOCALE_SERIAL: Mutex<()> = Mutex::new(());

thread_local! {
    static LOCALE_SERIAL_OWNED: Cell<bool> = const { Cell::new(false) };
}

struct LocaleSerial {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for LocaleSerial {
    fn drop(&mut self) {
        LOCALE_SERIAL_OWNED.with(|owned| owned.set(false));
    }
}

fn lock_locale_serial() -> Option<LocaleSerial> {
    if LOCALE_SERIAL_OWNED.with(Cell::get) {
        return None;
    }
    let lock = match LOCALE_SERIAL.lock() {
        Ok(lock) => lock,
        Err(poisoned) => poisoned.into_inner(),
    };
    LOCALE_SERIAL_OWNED.with(|owned| owned.set(true));
    Some(LocaleSerial { _lock: lock })
}

#[must_use]
pub struct LocaleGuard {
    previous: String,
    _serial: Option<LocaleSerial>,
}

impl Drop for LocaleGuard {
    fn drop(&mut self) {
        rust_i18n::set_locale(&self.previous);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalePreference {
    #[default]
    System,
    En,
    ZhCn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedError {
    pub message: String,
    pub error_id: String,
    pub code: String,
    pub external_quote: Option<String>,
    pub retryable: bool,
}

pub fn apply_locale(preference: LocalePreference, system_locale: Option<&str>) -> &'static str {
    let _serial = lock_locale_serial();
    set_locale(preference, system_locale)
}

pub fn scope_locale(preference: LocalePreference, system_locale: Option<&str>) -> LocaleGuard {
    let serial = lock_locale_serial();
    let previous = rust_i18n::locale().to_string();
    set_locale(preference, system_locale);
    LocaleGuard {
        previous,
        _serial: serial,
    }
}

fn set_locale(preference: LocalePreference, system_locale: Option<&str>) -> &'static str {
    let locale = match preference {
        LocalePreference::En => "en",
        LocalePreference::ZhCn => "zh-CN",
        LocalePreference::System => match system_locale
            .map(str::to_owned)
            .or_else(sys_locale::get_locale)
        {
            Some(value) if value.to_ascii_lowercase().starts_with("zh") => "zh-CN",
            _ => "en",
        },
    };
    rust_i18n::set_locale(locale);
    locale
}

pub fn notify_async_error(cx: &mut gpui_kit::AsyncApp, error: &AppError) {
    let message = localize_error(error).message;
    cx.update(|cx| {
        let Some(window) = cx.active_window() else {
            return;
        };
        if let Err(window_error) = window.update(cx, |_, window, cx| {
            Toast::error(message).push(window, cx);
        }) {
            logging::warn!(reason = ?window_error, "error notification window unavailable");
        }
    });
}

pub fn locale_from_setting(value: Option<&str>) -> LocalePreference {
    match value.unwrap_or("system").to_ascii_lowercase().as_str() {
        "en" => LocalePreference::En,
        "zh-cn" | "zhcn" | "zh" => LocalePreference::ZhCn,
        _ => LocalePreference::System,
    }
}

pub fn setting_from_locale(locale: LocalePreference) -> &'static str {
    match locale {
        LocalePreference::System => "system",
        LocalePreference::En => "en",
        LocalePreference::ZhCn => "zh-CN",
    }
}

pub fn localize_key(key: &str) -> String {
    rust_i18n::t!(key).into_owned()
}

pub fn localize_count<T: PartialEq + From<u8> + Display>(key: &str, count: T) -> String {
    rust_i18n::t!(&count_key(key, &count), count = count).into_owned()
}

fn count_key<T: PartialEq + From<u8>>(key: &str, count: &T) -> String {
    if *count == T::from(1) {
        format!("{key}_one")
    } else {
        key.to_owned()
    }
}

pub fn localize_code(code: &str, params: &serde_json::Map<String, Value>) -> String {
    let key = if code.starts_with("error.") || code.starts_with("task.stage.") {
        code.to_owned()
    } else {
        format!("error.{code}")
    };
    let template = rust_i18n::t!(&key).into_owned();
    let template = if template == key || template.contains("translation missing") {
        rust_i18n::t!("error.unknown", code = code).into_owned()
    } else {
        template
    };
    fill_params(&template, params)
}

pub fn localize_error(error: &AppError) -> LocalizedError {
    let params = error
        .params()
        .iter()
        .map(|(key, value)| (key.clone(), param_to_value(value)))
        .collect::<serde_json::Map<String, Value>>();
    let detail_message = error
        .params()
        .get("detail_key")
        .and_then(|value| match value {
            ParamValue::Text(key) => localize_detail_key(key, &params),
            _ => None,
        });
    LocalizedError {
        message: detail_message.unwrap_or_else(|| localize_code(error.code().as_str(), &params)),
        error_id: error.id().as_str().to_owned(),
        code: error.code().as_str().to_owned(),
        external_quote: error
            .external_message()
            .map(|message| message.as_str().to_owned()),
        retryable: error.retryable(),
    }
}

fn localize_detail_key(key: &str, params: &serde_json::Map<String, Value>) -> Option<String> {
    let lookup = if key.starts_with("error.") {
        key.to_owned()
    } else {
        format!("error.{key}")
    };
    let template = rust_i18n::t!(&lookup).into_owned();
    if template == lookup || template.contains("translation missing") {
        return None;
    }
    Some(fill_params(&template, params))
}

pub fn localize_stage(stage: &StageCode) -> String {
    let key = format!("task.stage.{}", stage.as_str());
    let message = rust_i18n::t!(&key).into_owned();
    if message.contains("translation missing") {
        String::new()
    } else {
        message
    }
}

pub fn localize_palette_error(error: &theme::PaletteError) -> String {
    let key = match error {
        theme::PaletteError::Parse => "theme.palette_error.parse",
        theme::PaletteError::TooLarge => "theme.palette_error.too_large",
        theme::PaletteError::ReservedId => "theme.palette_error.reserved_id",
        theme::PaletteError::MissingToken { .. } => "theme.palette_error.missing_token",
        theme::PaletteError::InvalidColor { .. } => "theme.palette_error.invalid_color",
        theme::PaletteError::Contrast { .. } => "theme.palette_error.contrast",
        _ => "theme.palette_error.parse",
    };
    rust_i18n::t!(key).into_owned()
}

fn fill_params(template: &str, params: &serde_json::Map<String, Value>) -> String {
    let mut output = template.to_owned();
    for (key, value) in params {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(value) => value.to_string(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        output = output.replace(&format!("%{{{key}}}"), &text);
    }
    output
}

fn param_to_value(value: &ParamValue) -> Value {
    match value {
        ParamValue::Text(text) => Value::String(text.clone()),
        ParamValue::Integer(integer) => Value::Number((*integer).into()),
        ParamValue::Bool(boolean) => Value::Bool(*boolean),
        _ => Value::Null,
    }
}

pub fn locale_map() -> BTreeMap<&'static str, LocalePreference> {
    BTreeMap::from([
        ("system", LocalePreference::System),
        ("en", LocalePreference::En),
        ("zh-CN", LocalePreference::ZhCn),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use app::ErrorCode;

    #[test]
    fn locale_scope_restores_the_locale_from_before_the_scope() {
        let outer = scope_locale(LocalePreference::En, None);
        assert_eq!(&*rust_i18n::locale(), "en");
        {
            let _nested = scope_locale(LocalePreference::ZhCn, None);
            assert_eq!(&*rust_i18n::locale(), "zh-CN");
            apply_locale(LocalePreference::ZhCn, None);
            assert_eq!(&*rust_i18n::locale(), "zh-CN");
        }
        assert_eq!(&*rust_i18n::locale(), "en");
        drop(outer);
    }

    #[test]
    fn locale_scope_recovers_after_a_panic_while_holding_the_serial() {
        let outcome = std::panic::catch_unwind(|| {
            let _guard = scope_locale(LocalePreference::ZhCn, None);
            panic!("locale scope panic");
        });
        assert!(outcome.is_err());
        let guard = scope_locale(LocalePreference::En, None);
        assert_eq!(&*rust_i18n::locale(), "en");
        drop(guard);
    }

    #[test]
    fn unknown_error_codes_fall_back_to_the_generic_message() {
        let _guard = scope_locale(LocalePreference::En, None);
        let message = localize_code("agent.code_that_is_not_localized", &serde_json::Map::new());
        assert_eq!(
            message,
            "An unexpected error occurred (agent.code_that_is_not_localized)."
        );
    }

    #[test]
    fn provider_detail_keys_localize_in_both_locales() {
        let cases = [
            (
                "providers.colab.service_unavailable",
                "The Colab media service is unavailable. Start the service and try again.",
                "Colab 媒体服务不可用，请启动服务后重试。",
            ),
            (
                "providers.colab.first_frame_conflict",
                "First-frame mode cannot be combined with reference media. Remove one of them and try again.",
                "首帧模式不能与参考媒体同时使用，请移除其中一项后重试。",
            ),
            (
                "providers.colab.media_too_large",
                "The reference media exceeds the size limit. Use a smaller image, video or audio file.",
                "参考媒体超出大小限制，请使用更小的图片、视频或音频文件。",
            ),
            (
                "providers.colab.out_of_memory",
                "The Colab service ran out of memory. Retry with smaller inputs or a lower resolution.",
                "Colab 服务内存不足，请使用更小的输入或更低的分辨率重试。",
            ),
            (
                "providers.colab.workflow_error",
                "The Colab workflow failed. Check the service logs and try again.",
                "Colab 工作流执行失败，请检查服务日志后重试。",
            ),
        ];
        for (key, english, chinese) in cases {
            let error = AppError::builder(ErrorCode::from_static("providers.task_failed"))
                .param("detail_key", key)
                .build();
            {
                let _guard = scope_locale(LocalePreference::En, None);
                assert_eq!(localize_error(&error).message, english);
            }
            {
                let _guard = scope_locale(LocalePreference::ZhCn, None);
                assert_eq!(localize_error(&error).message, chinese);
            }
        }
    }

    #[test]
    fn agent_error_codes_are_localized_in_both_locales() {
        for (locale, approval, sandbox, run_failed, turn_limit, tool_loop) in [
            (
                LocalePreference::En,
                "This approval request is no longer valid.",
                "Commands cannot run in a sandbox on this system.",
                "The assistant reply failed.",
                "The assistant reached the 64-step limit for one turn and paused before finishing. Click Continue to keep going.",
                "The assistant paused after repeating the same failing tool call. Check the workspace or adjust your request before continuing.",
            ),
            (
                LocalePreference::ZhCn,
                "此审批请求已失效。",
                "此系统无法在沙箱中运行命令。",
                "助手回复失败。",
                "助手已达到单次运行的 64 步工具调用上限，任务尚未完成并已暂停。点击“继续”可接着执行。",
                "助手因连续重复同一失败工具调用而已暂停。请检查工作区或调整指令后再继续。",
            ),
        ] {
            let _guard = scope_locale(locale, None);
            for (code, expected) in [
                ("agent.approval_invalid", approval),
                ("agent.sandbox_unavailable", sandbox),
                ("agent.run_failed", run_failed),
                ("agent.turn_limit_reached", turn_limit),
                ("agent.tool_loop_detected", tool_loop),
            ] {
                assert_eq!(
                    localize_code(code, &serde_json::Map::new()),
                    expected,
                    "{code}"
                );
            }
        }
    }

    #[test]
    fn english_counts_pick_the_singular_key_only_for_one() {
        let translate = |locale: &str, count: usize| {
            rust_i18n::t!(
                &count_key("models.count", &count),
                locale = locale,
                count = count
            )
            .into_owned()
        };
        assert_eq!(translate("en", 0), "0 models");
        assert_eq!(translate("en", 1), "1 model");
        assert_eq!(translate("en", 2), "2 models");
        assert_eq!(
            translate("zh-CN", 1),
            translate("zh-CN", 2).replace('2', "1")
        );
    }
}
