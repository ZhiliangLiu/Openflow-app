use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

use crate::contracts::{
    ModelConfig, ModelLimits, ModelReasoning, Protocol, ProviderConfig, ProviderError,
    ReasoningEfforts, ThinkingLevel,
};

const FALLBACK_CONTEXT_WINDOW: u64 = 262_144;
const FALLBACK_MAX_OUTPUT_TOKENS: u64 = 32_768;

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelCompat {
    pub max_tokens_field: String,
    pub supports_reasoning_effort: bool,
    pub requires_reasoning_content_on_assistant_messages: bool,
    pub thinking_format: Option<String>,
    pub supports_usage_in_streaming: bool,
    pub force_adaptive_thinking: bool,
}

pub fn model_compat(provider_id: &str, model_id: &str, protocol: Protocol) -> ModelCompat {
    model_compat_with_url(provider_id, model_id, protocol, None)
}

pub(crate) fn model_compat_for_config(config: &ProviderConfig, model_id: &str) -> ModelCompat {
    model_compat_with_url(&config.id, model_id, config.protocol, Some(&config.api_url))
}

fn model_compat_with_url(
    provider_id: &str,
    model_id: &str,
    protocol: Protocol,
    api_url: Option<&url::Url>,
) -> ModelCompat {
    let api = protocol.as_str();
    let detected = detect_compat(provider_id, api_url, protocol);
    let find_entry = |provider: &str, id: &str| {
        CATALOG.iter().find(|entry| {
            entry.id == id && entry.provider.eq_ignore_ascii_case(provider) && entry.api == api
        })
    };
    let entry = find_entry(provider_id, model_id)
        .or_else(|| find_entry(api_url.and_then(canonical_provider)?, model_id))
        .or_else(|| {
            let (prefix, suffix) = model_id.split_once('/')?;
            find_entry(prefix, suffix)
        })
        .or_else(|| {
            CATALOG.iter().find(|entry| {
                entry.id == model_id
                    && entry.api == api
                    && entry.requires_reasoning_content_on_assistant_messages
            })
        })
        .or_else(|| {
            let suffix = model_id.rsplit_once('/').map_or(model_id, |(_, tail)| tail);
            CATALOG.iter().find(|entry| {
                entry.id == suffix
                    && entry.api == api
                    && entry.requires_reasoning_content_on_assistant_messages
            })
        });
    let Some(entry) = entry else {
        return detected;
    };
    ModelCompat {
        max_tokens_field: entry
            .max_tokens_field
            .clone()
            .unwrap_or(detected.max_tokens_field),
        supports_reasoning_effort: entry
            .supports_reasoning_effort
            .unwrap_or(detected.supports_reasoning_effort),
        requires_reasoning_content_on_assistant_messages: entry
            .requires_reasoning_content_on_assistant_messages
            || detected.requires_reasoning_content_on_assistant_messages,
        thinking_format: entry
            .thinking_format
            .clone()
            .map(|format| {
                if format == "ant-ling" {
                    "deepseek".to_owned()
                } else {
                    format
                }
            })
            .or(detected.thinking_format),
        supports_usage_in_streaming: entry.supports_usage_in_streaming,
        force_adaptive_thinking: entry.force_adaptive_thinking,
    }
}

fn canonical_provider(api_url: &url::Url) -> Option<&'static str> {
    let host = api_url.host_str()?.to_ascii_lowercase();
    [
        ("deepseek.com", "deepseek"),
        ("api.openai.com", "openai"),
        ("api.anthropic.com", "anthropic"),
        ("api.z.ai", "zai"),
        ("open.bigmodel.cn", "zai-coding-cn"),
        ("api.together.ai", "together"),
        ("api.together.xyz", "together"),
        ("api.moonshot.cn", "moonshotai-cn"),
        ("api.moonshot.ai", "moonshotai"),
        ("openrouter.ai", "openrouter"),
        ("gateway.ai.cloudflare.com", "cloudflare-ai-gateway"),
        ("integrate.api.nvidia.com", "nvidia"),
        ("api.ant-ling.com", "ant-ling"),
        ("api.x.ai", "xai"),
    ]
    .into_iter()
    .find(|(domain, _)| {
        host.strip_suffix(*domain)
            .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
    })
    .map(|(_, provider)| provider)
}

fn detect_compat(provider_id: &str, api_url: Option<&url::Url>, protocol: Protocol) -> ModelCompat {
    let canonical = api_url.and_then(canonical_provider);
    let is_provider =
        |id: &str| provider_id.eq_ignore_ascii_case(id) || canonical.is_some_and(|name| name == id);
    let is_deepseek = is_provider("deepseek");
    let is_zai = is_provider("zai") || is_provider("zai-coding-cn");
    let is_together = is_provider("together");
    let is_moonshot = is_provider("moonshotai") || is_provider("moonshotai-cn");
    let is_openrouter = is_provider("openrouter");
    let is_cloudflare_ai_gateway = is_provider("cloudflare-ai-gateway");
    let is_nvidia = is_provider("nvidia");
    let is_ant_ling = is_provider("ant-ling");
    let is_grok = is_provider("xai");
    let is_github_copilot = is_provider("github-copilot");
    let (supports_reasoning_effort, requires_reasoning_content, thinking_format) = match protocol {
        Protocol::OpenAiCompletions => (
            !is_grok
                && !is_zai
                && !is_moonshot
                && !is_together
                && !is_cloudflare_ai_gateway
                && !is_nvidia
                && !is_ant_ling,
            is_deepseek,
            if is_deepseek || is_ant_ling {
                Some("deepseek")
            } else if is_zai {
                Some("zai")
            } else if is_together {
                Some("together")
            } else if is_openrouter {
                Some("openrouter")
            } else {
                None
            },
        ),
        Protocol::OpenAiResponses => (!is_github_copilot, false, None),
        Protocol::AnthropicMessages => (false, false, None),
    };
    ModelCompat {
        max_tokens_field: "max_tokens".to_owned(),
        supports_reasoning_effort,
        requires_reasoning_content_on_assistant_messages: requires_reasoning_content,
        thinking_format: thinking_format.map(str::to_owned),
        supports_usage_in_streaming: true,
        force_adaptive_thinking: false,
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogEntry {
    id: String,
    provider: String,
    api: String,
    #[serde(default)]
    reasoning: bool,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    max_tokens: Option<u64>,
    #[serde(default)]
    thinking_level_map: Option<BTreeMap<String, Option<String>>>,
    #[serde(default)]
    force_adaptive_thinking: bool,
    #[serde(default)]
    max_tokens_field: Option<String>,
    #[serde(default)]
    supports_reasoning_effort: Option<bool>,
    #[serde(default)]
    requires_reasoning_content_on_assistant_messages: bool,
    #[serde(default)]
    thinking_format: Option<String>,
    #[serde(default = "default_true")]
    supports_usage_in_streaming: bool,
}

static CATALOG: LazyLock<Vec<CatalogEntry>> =
    LazyLock::new(|| serde_json::from_str(include_str!("model_catalog.json")).unwrap_or_default());

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LimitEntry {
    id: String,
    context_window: u64,
    max_tokens: u64,
}

#[derive(Clone, Debug)]
struct CompiledLimit {
    name: String,
    pattern: Regex,
    context_window: u64,
    max_tokens: u64,
}

static LIMITS: LazyLock<Vec<LimitEntry>> =
    LazyLock::new(|| serde_json::from_str(include_str!("model_limits.json")).unwrap_or_default());

static NORMALIZED_CATALOG: LazyLock<Vec<(String, &'static CatalogEntry)>> = LazyLock::new(|| {
    CATALOG
        .iter()
        .map(|entry| (normalize_model_id(&entry.id), entry))
        .collect()
});

static COMPILED_LIMITS: LazyLock<Vec<CompiledLimit>> = LazyLock::new(|| {
    let mut compiled = LIMITS
        .iter()
        .filter_map(|entry| {
            let name = normalize_model_id(&entry.id);
            let pattern = limit_pattern(&name)?;
            Some(CompiledLimit {
                name,
                pattern,
                context_window: entry.context_window,
                max_tokens: entry.max_tokens,
            })
        })
        .collect::<Vec<_>>();
    compiled.sort_by_key(|left| std::cmp::Reverse(left.name.len()));
    compiled
});

static DATE_ALIAS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"-\d{8}$").ok());

static DISTILLED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?:^|-)(?:distill(?:ed)?|fine-?tuned?)(?:-|$)").ok());

static SUFFIX: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"-(?:latest|free|nitro|online|thinking|non-thinking|reasoning|low|medium|high|xhigh|max|off|v-\d+-\d+)$")
        .ok()
});

static CLAUDE_ORDER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(^|-)(?:claude-)?(\d+(?:-\d+)?)-(opus|sonnet|haiku|fable)($|-)").ok()
});

static DATE_IN_NAME: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"-(20\d{2})-(\d{2})-(\d{2})($|-)").ok());

pub(crate) fn model_limits(provider_id: &str, model: &ModelConfig) -> ModelLimits {
    let (table_window, table_output) = find_model_context_limits(&model.id)
        .map(|limits| (Some(limits.context_window), Some(limits.max_output_tokens)))
        .unwrap_or((None, None));
    let need_catalog = (model.context_window.is_none() && table_window.is_none())
        || (model.max_output_tokens.is_none() && table_output.is_none());
    let (catalog_window, catalog_output) = if need_catalog {
        catalog_limits(provider_id, &model.id)
    } else {
        (None, None)
    };
    let context_window = model
        .context_window
        .or(table_window)
        .or(catalog_window)
        .unwrap_or(FALLBACK_CONTEXT_WINDOW);
    let max_output_tokens = if context_window == 0 {
        0
    } else {
        model
            .max_output_tokens
            .or(table_output)
            .or(catalog_output)
            .unwrap_or(FALLBACK_MAX_OUTPUT_TOKENS)
            .min(context_window)
            .max(1)
    };
    ModelLimits {
        context_window,
        max_output_tokens,
    }
}

fn catalog_limits(provider_id: &str, id: &str) -> (Option<u64>, Option<u64>) {
    let Some(matches) = catalog_matches_normalized(id) else {
        return (None, None);
    };
    let exact = matches
        .iter()
        .find(|entry| entry.provider.eq_ignore_ascii_case(provider_id));
    let candidates = exact
        .map(|entry| vec![*entry])
        .unwrap_or_else(|| matches.to_vec());
    (
        common_value(candidates.iter().map(|entry| entry.context_window)),
        common_value(candidates.iter().map(|entry| entry.max_tokens)),
    )
}

fn catalog_matches_normalized(id: &str) -> Option<Vec<&'static CatalogEntry>> {
    let mut name = normalize_model_id(id);
    if DISTILLED
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(&name))
    {
        return None;
    }
    loop {
        let matches = NORMALIZED_CATALOG
            .iter()
            .filter(|(candidate, _)| *candidate == name)
            .map(|(_, entry)| *entry)
            .collect::<Vec<_>>();
        if !matches.is_empty() {
            return Some(matches);
        }
        let stripped = replace_pattern(&SUFFIX, &name, "");
        if stripped == name {
            break;
        }
        name = stripped;
    }
    let alias = replace_pattern(&DATE_ALIAS, &name, "");
    if alias != name {
        let matches = NORMALIZED_CATALOG
            .iter()
            .filter(|(candidate, _)| *candidate == alias)
            .map(|(_, entry)| *entry)
            .collect::<Vec<_>>();
        if !matches.is_empty() {
            return Some(matches);
        }
    }
    None
}

pub(crate) fn model_reasoning(
    provider_id: &str,
    model: &ModelConfig,
    protocol: Protocol,
) -> ModelReasoning {
    model_reasoning_with_url(provider_id, model, protocol, None)
}

pub(crate) fn model_reasoning_for_config(
    config: &ProviderConfig,
    model: &ModelConfig,
    protocol: Protocol,
) -> ModelReasoning {
    model_reasoning_with_url(&config.id, model, protocol, Some(&config.api_url))
}

fn model_reasoning_with_url(
    provider_id: &str,
    model: &ModelConfig,
    protocol: Protocol,
    api_url: Option<&url::Url>,
) -> ModelReasoning {
    let matches = catalog_matches(&model.id);
    let find_entry = |provider: &str| {
        matches.iter().copied().find(|entry| {
            entry.provider.eq_ignore_ascii_case(provider) && entry.api == protocol.as_str()
        })
    };
    let base = find_entry(provider_id)
        .or_else(|| find_entry(api_url.and_then(canonical_provider)?));
    let candidates = if let Some(entry) = base {
        vec![entry]
    } else {
        let same_protocol = matches
            .iter()
            .copied()
            .filter(|entry| entry.api == protocol.as_str())
            .collect::<Vec<_>>();
        if same_protocol.is_empty() {
            matches
        } else {
            same_protocol
        }
    };
    let supported = candidates
        .iter()
        .map(|entry| supported_levels(entry))
        .collect::<Vec<_>>();
    let inherited = if candidates.is_empty() {
        ThinkingLevel::DEFAULT_INHERITED.to_vec()
    } else {
        ThinkingLevel::ALL
            .into_iter()
            .filter(|level| {
                supported.iter().all(|levels| levels.contains(level))
                    && candidates
                        .iter()
                        .all(|entry| wire_value(entry, *level) == wire_value(candidates[0], *level))
            })
            .collect()
    };
    let levels = match &model.reasoning_efforts {
        ReasoningEfforts::Inherit => inherited,
        ReasoningEfforts::Disabled => Vec::new(),
        ReasoningEfforts::Explicit(levels) => ThinkingLevel::ALL
            .into_iter()
            .filter(|level| levels.contains_key(level))
            .collect(),
    };
    let mut wire_values = BTreeMap::new();
    for level in &levels {
        let wire = match &model.reasoning_efforts {
            ReasoningEfforts::Explicit(levels) => levels.get(level).cloned().flatten(),
            ReasoningEfforts::Inherit | ReasoningEfforts::Disabled => candidates
                .first()
                .and_then(|entry| wire_value(entry, *level))
                .or_else(|| {
                    if *level == ThinkingLevel::Off {
                        None
                    } else {
                        Some(level.as_str().to_owned())
                    }
                }),
        };
        if let Some(wire) = wire {
            wire_values.insert(*level, wire);
        }
    }
    let explicit_anthropic = protocol == Protocol::AnthropicMessages
        && matches!(&model.reasoning_efforts, ReasoningEfforts::Explicit(_));
    let force_adaptive_thinking = explicit_anthropic
        || candidates
            .first()
            .is_some_and(|entry| entry.force_adaptive_thinking);
    ModelReasoning {
        levels,
        wire_values,
        force_adaptive_thinking,
    }
}

fn catalog_matches(id: &str) -> Vec<&'static CatalogEntry> {
    let exact: Vec<&'static CatalogEntry> = CATALOG.iter().filter(|entry| entry.id == id).collect();
    if !exact.is_empty() {
        return exact;
    }
    if let Some((prefix, suffix)) = id.split_once('/') {
        return CATALOG
            .iter()
            .filter(|entry| entry.id == suffix && entry.provider.eq_ignore_ascii_case(prefix))
            .collect();
    }
    Vec::new()
}

fn supported_levels(entry: &CatalogEntry) -> Vec<ThinkingLevel> {
    if !entry.reasoning {
        return vec![ThinkingLevel::Off];
    }
    ThinkingLevel::ALL
        .into_iter()
        .filter(|level| {
            let mapped = entry
                .thinking_level_map
                .as_ref()
                .and_then(|map| map.get(level.as_str()));
            if mapped.is_some_and(Option::is_none) {
                return false;
            }
            if matches!(*level, ThinkingLevel::Xhigh | ThinkingLevel::Max) {
                return mapped.is_some();
            }
            true
        })
        .collect()
}

fn wire_value(entry: &CatalogEntry, level: ThinkingLevel) -> Option<String> {
    if let Some(value) = entry
        .thinking_level_map
        .as_ref()
        .and_then(|map| map.get(level.as_str()))
        && let Some(value) = value
    {
        return Some(value.clone());
    }
    if level == ThinkingLevel::Off {
        None
    } else {
        Some(level.as_str().to_owned())
    }
}

fn common_value(values: impl Iterator<Item = Option<u64>>) -> Option<u64> {
    let values = values.collect::<Vec<_>>();
    let first = values.first().copied().flatten();
    if values.iter().all(|value| *value == first) {
        first
    } else {
        None
    }
}

fn find_model_context_limits(model_id: &str) -> Option<ModelLimits> {
    if let Some(entry) = LIMITS.iter().find(|entry| entry.id == model_id) {
        return Some(ModelLimits {
            context_window: entry.context_window,
            max_output_tokens: entry.max_tokens,
        });
    }
    let mut name = normalize_model_id(model_id);
    if DISTILLED
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(&name))
    {
        return None;
    }
    loop {
        if let Some(limit) = COMPILED_LIMITS
            .iter()
            .find(|entry| entry.pattern.is_match(&name))
        {
            return Some(ModelLimits {
                context_window: limit.context_window,
                max_output_tokens: limit.max_tokens,
            });
        }
        let stripped = replace_pattern(&SUFFIX, &name, "");
        if stripped == name {
            break;
        }
        name = stripped;
    }
    let alias = replace_pattern(&DATE_ALIAS, &name, "");
    if alias != name
        && let Some(limit) = COMPILED_LIMITS
            .iter()
            .find(|entry| entry.pattern.is_match(&alias))
        && (limit.name.starts_with("gpt-5")
            || limit.name.starts_with("gpt-6")
            || limit.name.starts_with("gpt-4-1")
            || limit.name.starts_with("claude-"))
    {
        return Some(ModelLimits {
            context_window: limit.context_window,
            max_output_tokens: limit.max_tokens,
        });
    }
    None
}

fn normalize_model_id(id: &str) -> String {
    let normalized = id.nfkc().collect::<String>();
    let trimmed = normalized.trim().to_lowercase();
    let mut separated = String::with_capacity(trimmed.len() + 8);
    let mut previous: Option<char> = None;
    for character in trimmed.chars() {
        if let Some(previous) = previous
            && (previous.is_ascii_alphabetic() && character.is_ascii_digit()
                || previous.is_ascii_digit() && character.is_ascii_alphabetic())
        {
            separated.push('-');
        }
        separated.push(character);
        previous = Some(character);
    }
    let mut replaced = String::with_capacity(separated.len());
    for character in separated.chars() {
        if character.is_alphanumeric() {
            replaced.push(character);
        } else {
            replaced.push('-');
        }
    }
    let trimmed = replaced.trim_matches('-').to_owned();
    let reordered = replace_pattern(&CLAUDE_ORDER, &trimmed, "${1}claude-$3-$2$4");
    replace_pattern(&DATE_IN_NAME, &reordered, "-$1$2$3$4")
}

fn replace_pattern(regex: &Option<Regex>, text: &str, replacement: &str) -> String {
    regex
        .as_ref()
        .map(|regex| regex.replace_all(text, replacement).into_owned())
        .unwrap_or_else(|| text.to_owned())
}

fn limit_pattern(name: &str) -> Option<Regex> {
    let characters = name.chars().collect::<Vec<_>>();
    let mut pattern = String::new();
    for (index, character) in characters.iter().enumerate() {
        if *character == '-' {
            let previous = index.checked_sub(1).and_then(|index| characters.get(index));
            let next = characters.get(index + 1);
            if previous.is_some_and(|value| value.is_ascii_lowercase())
                || next.is_some_and(|value| value.is_ascii_lowercase())
            {
                pattern.push_str("-?");
            } else {
                pattern.push('-');
            }
            continue;
        }
        pattern.push_str(&regex::escape(&character.to_string()));
    }
    Regex::new(&format!(r"(?:^|-){}", pattern)).ok()
}

pub(crate) fn parse_provider_config(
    value: &serde_json::Value,
) -> Result<(ProviderConfig, logging::Secret<String>), ProviderError> {
    let object = value
        .as_object()
        .ok_or_else(|| ProviderError::invalid_config("provider config must be an object"))?;
    let id = object
        .get("id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| ProviderError::invalid_config("provider config is missing an id"))?
        .to_owned();
    let label = object
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(&id)
        .to_owned();
    let api_url = object
        .get("apiUrl")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ProviderError::invalid_config("provider config is missing apiUrl"))?;
    let api_url = url::Url::parse(api_url)
        .map_err(|_| ProviderError::invalid_config("provider apiUrl is invalid"))?;
    let protocol = match object.get("protocol").and_then(serde_json::Value::as_str) {
        Some("openai-completions") => Protocol::OpenAiCompletions,
        Some("openai-responses") => Protocol::OpenAiResponses,
        Some("anthropic-messages") => Protocol::AnthropicMessages,
        _ => {
            return Err(ProviderError::invalid_config(
                "provider protocol is invalid",
            ));
        }
    };
    let api_key = match object.get("apiKey") {
        Some(serde_json::Value::String(value)) => value.clone(),
        Some(serde_json::Value::Null) | None => String::new(),
        Some(_) => {
            return Err(ProviderError::invalid_config(
                "provider apiKey must be a string",
            ));
        }
    };
    let headers = match object.get("headers") {
        Some(serde_json::Value::Object(headers)) => headers
            .iter()
            .map(|(name, value)| {
                value
                    .as_str()
                    .map(|value| (name.clone(), value.to_owned()))
                    .ok_or_else(|| {
                        ProviderError::invalid_config("provider header value must be a string")
                    })
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(serde_json::Value::Null) | None => Vec::new(),
        Some(_) => {
            return Err(ProviderError::invalid_config(
                "provider headers must be an object",
            ));
        }
    };
    let max_request_bytes = optional_positive_u64(object, "maxRequestBytes")?;
    let max_request_image_bytes = optional_positive_u64(object, "maxRequestImageBytes")?;
    let models = object
        .get("models")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ProviderError::invalid_config("provider config is missing models"))?
        .iter()
        .map(parse_model_config)
        .collect::<Result<Vec<_>, _>>()?;
    let mut extra = object.clone();
    for key in [
        "id",
        "label",
        "apiUrl",
        "apiKey",
        "headers",
        "protocol",
        "maxRequestBytes",
        "maxRequestImageBytes",
        "models",
    ] {
        extra.remove(key);
    }
    let config = ProviderConfig {
        id,
        label,
        api_url,
        protocol,
        headers,
        models,
        max_request_bytes,
        max_request_image_bytes,
        extra,
    };
    config.validate()?;
    Ok((config, logging::Secret::new(api_key)))
}

fn optional_positive_u64(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<u64>, ProviderError> {
    match object.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|value| *value > 0)
            .map(Some)
            .ok_or_else(|| {
                ProviderError::invalid_config(format!("{key} must be a positive integer"))
            }),
    }
}

fn parse_model_config(value: &serde_json::Value) -> Result<ModelConfig, ProviderError> {
    let object = value
        .as_object()
        .ok_or_else(|| ProviderError::invalid_config("provider model must be an object"))?;
    let id = object
        .get("id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| ProviderError::invalid_config("provider model is missing an id"))?;
    let label = object
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(id);
    let context_window = optional_positive_u64(object, "contextWindow")?;
    let max_output_tokens = optional_positive_u64(object, "maxOutputTokens")?;
    let reasoning_efforts = match object.get("reasoningEfforts") {
        None => ReasoningEfforts::Inherit,
        Some(serde_json::Value::Bool(false)) => ReasoningEfforts::Disabled,
        Some(serde_json::Value::Object(efforts)) => {
            let mut levels = std::collections::BTreeMap::new();
            for (name, value) in efforts {
                let level = ThinkingLevel::parse(name).ok_or_else(|| {
                    ProviderError::invalid_config("provider reasoning level is invalid")
                })?;
                let wire = match value {
                    serde_json::Value::Null => None,
                    serde_json::Value::String(value) => Some(value.clone()),
                    _ => {
                        return Err(ProviderError::invalid_config(
                            "provider reasoning value must be a string or null",
                        ));
                    }
                };
                levels.insert(level, wire);
            }
            ReasoningEfforts::Explicit(levels)
        }
        Some(_) => {
            return Err(ProviderError::invalid_config(
                "provider reasoningEfforts must be false or an object",
            ));
        }
    };
    let mut extra = object.clone();
    for key in [
        "id",
        "label",
        "contextWindow",
        "maxOutputTokens",
        "reasoningEfforts",
    ] {
        extra.remove(key);
    }
    Ok(ModelConfig {
        id: id.to_owned(),
        label: label.to_owned(),
        context_window,
        max_output_tokens,
        reasoning_efforts,
        extra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_compat_reads_catalog_fields_and_defaults_unknown_models() {
        let deepseek = crate::model_compat(
            "deepseek",
            "deepseek-v4.1-flash",
            Protocol::OpenAiCompletions,
        );
        assert!(deepseek.requires_reasoning_content_on_assistant_messages);
        assert!(deepseek.supports_reasoning_effort);
        assert_eq!(deepseek.thinking_format.as_deref(), Some("deepseek"));

        let openrouter = crate::model_compat(
            "openrouter",
            "deepseek/deepseek-v4.1-flash",
            Protocol::OpenAiCompletions,
        );
        assert!(openrouter.requires_reasoning_content_on_assistant_messages);
        assert_eq!(openrouter.thinking_format.as_deref(), Some("openrouter"));

        let unknown = crate::model_compat("unknown", "unknown-model", Protocol::OpenAiCompletions);
        assert!(!unknown.requires_reasoning_content_on_assistant_messages);
        assert_eq!(unknown.thinking_format, None);
        assert_eq!(unknown.max_tokens_field, "max_tokens");
        assert!(unknown.supports_reasoning_effort);
        assert!(unknown.supports_usage_in_streaming);
        assert!(!unknown.force_adaptive_thinking);
    }

    fn inherited_levels(provider_id: &str, model_id: &str) -> Vec<ThinkingLevel> {
        model_reasoning(
            provider_id,
            &ModelConfig::new(model_id, model_id),
            Protocol::OpenAiCompletions,
        )
        .levels
    }

    fn compat_at(
        provider_id: &str,
        api_url: &str,
        model_id: &str,
        protocol: Protocol,
    ) -> ModelCompat {
        let config = ProviderConfig::new(provider_id, url::Url::parse(api_url).unwrap(), protocol);
        model_compat_for_config(&config, model_id)
    }

    #[test]
    fn deepseek_flash_offers_low_thinking_and_pro_does_not() {
        for model_id in ["deepseek-flash", "deepseek-v4.1-flash", "deepseek-v4-pro"] {
            let compat = model_compat("deepseek", model_id, Protocol::OpenAiCompletions);
            assert!(compat.supports_reasoning_effort, "{model_id}");
            assert!(
                compat.requires_reasoning_content_on_assistant_messages,
                "{model_id}"
            );
            assert_eq!(
                compat.thinking_format.as_deref(),
                Some("deepseek"),
                "{model_id}"
            );
        }
        for model_id in [
            "deepseek-flash",
            "deepseek-v4.1-flash",
            "deepseek-v4-1-flash-260910",
            "deepseek-v4-flash-ga-260731",
            "deepseek-v4-flash-260425",
        ] {
            assert!(
                inherited_levels("deepseek", model_id).contains(&ThinkingLevel::Low),
                "{model_id}"
            );
        }
        for model_id in [
            "deepseek-v4-pro",
            "deepseek-v4-pro-ga-260813",
            "deepseek-v4-pro-260425",
        ] {
            let levels = inherited_levels("deepseek", model_id);
            assert!(!levels.contains(&ThinkingLevel::Low), "{model_id}");
            assert!(levels.contains(&ThinkingLevel::High), "{model_id}");
        }
        for model_id in ["deepseek/deepseek-flash", "deepseek/deepseek-v4.1-flash"] {
            let compat = model_compat("openrouter", model_id, Protocol::OpenAiCompletions);
            assert_eq!(
                compat.thinking_format.as_deref(),
                Some("openrouter"),
                "{model_id}"
            );
            assert!(
                inherited_levels("openrouter", model_id).contains(&ThinkingLevel::Low),
                "{model_id}"
            );
        }
    }

    #[test]
    fn custom_provider_ignores_reasoning_levels_from_other_protocols() {
        let model_id = "deepseek/deepseek-v4.1-flash";
        assert!(
            catalog_matches(model_id)
                .iter()
                .any(|entry| entry.api == Protocol::AnthropicMessages.as_str())
        );
        assert_eq!(
            inherited_levels("custom", model_id),
            vec![
                ThinkingLevel::Off,
                ThinkingLevel::Low,
                ThinkingLevel::High,
                ThinkingLevel::Max,
            ]
        );
    }

    #[test]
    fn custom_providers_inherit_reasoning_levels_from_the_api_host() {
        use ThinkingLevel::{High, Low, Max, Off};

        for (api_url, model_id, expected) in [
            (
                "https://api.deepseek.com/v1",
                "deepseek-v4.1-flash",
                vec![Off, Low, High, Max],
            ),
            (
                "https://api.deepseek.com/v1",
                "deepseek-v4-pro",
                vec![Off, High, Max],
            ),
            // An unknown relay only offers what every same-protocol vendor shares.
            (
                "https://relay.example.com/v1",
                "deepseek-v4.1-flash",
                vec![Low, High, Max],
            ),
        ] {
            let config = ProviderConfig::new(
                "custom-ds",
                url::Url::parse(api_url).unwrap(),
                Protocol::OpenAiCompletions,
            );
            let reasoning = model_reasoning_for_config(
                &config,
                &ModelConfig::new(model_id, model_id),
                config.protocol,
            );
            assert_eq!(reasoning.levels, expected, "{api_url} {model_id}");
        }
    }

    #[test]
    fn canonical_provider_matches_whole_domains_only() {
        for (host, expected) in [
            ("deepseek.com", Some("deepseek")),
            ("api.deepseek.com", Some("deepseek")),
            ("api.openai.com", Some("openai")),
            ("api.anthropic.com", Some("anthropic")),
            ("API.Z.AI", Some("zai")),
            ("open.bigmodel.cn", Some("zai-coding-cn")),
            ("api.together.ai", Some("together")),
            ("api.together.xyz", Some("together")),
            ("api.moonshot.cn", Some("moonshotai-cn")),
            ("api.moonshot.ai", Some("moonshotai")),
            ("openrouter.ai", Some("openrouter")),
            ("gateway.ai.cloudflare.com", Some("cloudflare-ai-gateway")),
            ("integrate.api.nvidia.com", Some("nvidia")),
            ("api.ant-ling.com", Some("ant-ling")),
            ("api.x.ai", Some("xai")),
            ("notdeepseek.com", None),
            ("myopenrouter.ai", None),
            ("openrouter.ai.example.com", None),
            ("api.moonshot.example.com", None),
            ("fooapi.x.ai", None),
        ] {
            let url = url::Url::parse(&format!("https://{host}/v1")).unwrap();
            assert_eq!(canonical_provider(&url), expected, "{host}");
        }
    }

    #[test]
    fn catalog_reasoning_effort_support_is_explicit_for_openai_protocols() {
        assert!(!CATALOG.is_empty());
        for entry in CATALOG.iter() {
            assert_eq!(
                entry.supports_reasoning_effort.is_some(),
                entry.api != Protocol::AnthropicMessages.as_str(),
                "{}/{}",
                entry.provider,
                entry.id
            );
        }
        for (provider_id, model_id, protocol, expected) in [
            ("openai", "gpt-5.4", Protocol::OpenAiResponses, true),
            ("xai", "grok-4.3", Protocol::OpenAiResponses, true),
            ("github-copilot", "gpt-5.4", Protocol::OpenAiResponses, false),
            ("moonshotai", "kimi-k2.6", Protocol::OpenAiCompletions, false),
            ("moonshotai", "kimi-k3", Protocol::OpenAiCompletions, true),
            ("zai", "glm-4.7", Protocol::OpenAiCompletions, false),
            ("zai", "glm-5.3", Protocol::OpenAiCompletions, true),
            ("custom", "zai/glm-4.7", Protocol::OpenAiCompletions, false),
            ("xai", "unknown-model", Protocol::OpenAiCompletions, false),
            ("nvidia", "unknown-model", Protocol::OpenAiCompletions, false),
        ] {
            assert_eq!(
                model_compat(provider_id, model_id, protocol).supports_reasoning_effort,
                expected,
                "{provider_id}/{model_id}"
            );
        }
        let together = model_compat(
            "together",
            "MiniMaxAI/MiniMax-M2.7",
            Protocol::OpenAiCompletions,
        );
        assert_eq!(together.thinking_format.as_deref(), Some("together"));
        assert!(!together.supports_reasoning_effort);
    }

    #[test]
    fn custom_providers_detect_compat_from_the_api_host() {
        for api_url in ["https://api.x.ai/v1", "https://integrate.api.nvidia.com/v1"] {
            let compat = compat_at(
                "custom",
                api_url,
                "unknown-model",
                Protocol::OpenAiCompletions,
            );
            assert!(!compat.supports_reasoning_effort, "{api_url}");
            assert_eq!(compat.thinking_format, None, "{api_url}");
        }

        let deepseek = compat_at(
            "custom",
            "https://api.deepseek.com/v1",
            "unknown-model",
            Protocol::OpenAiCompletions,
        );
        assert!(deepseek.supports_reasoning_effort);
        assert!(deepseek.requires_reasoning_content_on_assistant_messages);
        assert_eq!(deepseek.thinking_format.as_deref(), Some("deepseek"));

        let lookalike = compat_at(
            "custom",
            "https://notdeepseek.com/v1",
            "unknown-model",
            Protocol::OpenAiCompletions,
        );
        assert_eq!(lookalike.thinking_format, None);

        let zai = compat_at(
            "custom",
            "https://api.z.ai/api/paas/v4",
            "glm-5.3",
            Protocol::OpenAiCompletions,
        );
        assert!(zai.supports_reasoning_effort);
        assert_eq!(zai.thinking_format.as_deref(), Some("zai"));

        let relay = compat_at(
            "my-relay",
            "https://relay.example.com/v1",
            "deepseek/deepseek-flash",
            Protocol::OpenAiCompletions,
        );
        assert!(relay.supports_reasoning_effort);
        assert_eq!(relay.thinking_format.as_deref(), Some("deepseek"));
    }

    #[test]
    fn normalize_model_id_reorders_claude_versions_without_duplicating_prefix() {
        assert_eq!(normalize_model_id("claude-4-5-sonnet"), "claude-sonnet-4-5");
        assert_eq!(
            normalize_model_id("anthropic/claude-3-haiku"),
            "anthropic-claude-haiku-3"
        );
    }
}
