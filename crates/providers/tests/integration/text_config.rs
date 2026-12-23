use std::collections::BTreeMap;

use providers::*;

#[test]
fn model_limits_follow_config_then_table_then_catalog() {
    let model = ModelConfig::new("deepseek-v4-flash", "DeepSeek");
    let limits = model_limits("deepseek", &model);
    assert_eq!(limits, ModelLimits::new(1_048_576, 393_216));

    let configured = ModelConfig::new("deepseek-v4-flash", "DeepSeek")
        .with_output_limits(Some(64_000), Some(8_000));
    let limits = model_limits("deepseek", &configured);
    assert_eq!(limits.context_window, 64_000);
    assert_eq!(limits.max_output_tokens, 8_000);

    let partial =
        ModelConfig::new("deepseek-v4-flash", "DeepSeek").with_output_limits(Some(64_000), None);
    let limits = model_limits("deepseek", &partial);
    assert_eq!(limits.context_window, 64_000);
    assert_eq!(limits.max_output_tokens, 64_000);

    let partial =
        ModelConfig::new("deepseek-v4-flash", "DeepSeek").with_output_limits(None, Some(8_000));
    let limits = model_limits("deepseek", &partial);
    assert_eq!(limits.context_window, 1_048_576);
    assert_eq!(limits.max_output_tokens, 8_000);

    let capped = ModelConfig::new("deepseek-v4-flash", "DeepSeek")
        .with_output_limits(Some(8_000), Some(16_000));
    let limits = model_limits("deepseek", &capped);
    assert_eq!(limits.context_window, 8_000);
    assert_eq!(limits.max_output_tokens, 8_000);

    let configured =
        ModelConfig::new("local-model", "Local").with_output_limits(Some(64_000), Some(8_000));
    let limits = model_limits("local", &configured);
    assert_eq!(limits.context_window, 64_000);
    assert_eq!(limits.max_output_tokens, 8_000);

    let unknown = ModelConfig::new("local-model", "Local");
    let limits = model_limits("local", &unknown);
    assert_eq!(limits, ModelLimits::new(262_144, 32_768));

    let zero = ModelConfig::new("local-model", "Local").with_output_limits(Some(0), None);
    assert_eq!(model_limits("local", &zero), ModelLimits::new(0, 0));

    // The curated table still precedes per-provider catalog values, so models
    // that already have curated limits keep the window they had before.
    let shared = ModelConfig::new("gpt-5.4", "GPT");
    for provider in ["openai", "cloudflare-ai-gateway", "github-copilot", "opencode"] {
        assert_eq!(
            model_limits(provider, &shared),
            ModelLimits::new(1_050_000, 128_000),
            "{provider}"
        );
    }
    let shared = ModelConfig::new("gpt-5.5", "GPT");
    for provider in ["openai", "opencode"] {
        assert_eq!(
            model_limits(provider, &shared).context_window,
            1_050_000,
            "{provider}"
        );
    }
    let glm = ModelConfig::new("glm-5", "GLM");
    assert_eq!(
        model_limits("zai", &glm),
        ModelLimits::new(200_000, 128_000)
    );
}

#[test]
fn model_limits_match_dates_aliases_and_reject_distilled_names() {
    let dated = ModelConfig::new("gpt-5.4-2026-01-01", "GPT");
    let limits = model_limits("openai", &dated);
    assert_eq!(limits.context_window, 1_050_000);

    let distilled = ModelConfig::new("distill-gpt-5.4", "Distill");
    let limits = model_limits("openai", &distilled);
    assert_eq!(limits.context_window, 262_144);
}

#[test]
fn model_limits_use_the_provider_catalog_for_models_outside_the_table() {
    let model = ModelConfig::new("claude-opus-4.7", "Claude");
    assert_eq!(
        model_limits("cloudflare-ai-gateway", &model),
        ModelLimits::new(1_000_000, 128_000)
    );
    assert_eq!(
        model_limits("github-copilot", &model),
        ModelLimits::new(1_000_000, 32_000)
    );
    assert_eq!(
        model_limits("minimax", &model),
        ModelLimits::new(1_000_000, 32_768)
    );

    let dated = ModelConfig::new("claude-opus-4.7-2026-01-01", "Claude");
    assert_eq!(
        model_limits("cloudflare-ai-gateway", &dated),
        ModelLimits::new(1_000_000, 128_000)
    );
}

#[test]
fn unknown_reasoning_defaults_to_off_low_medium_high() {
    let model = ModelConfig::new("unknown-model", "Unknown");
    let reasoning = model_reasoning("local", &model, Protocol::OpenAiCompletions);
    assert_eq!(
        reasoning.levels,
        vec![
            ThinkingLevel::Off,
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High
        ]
    );
    assert_eq!(
        reasoning
            .wire_values
            .get(&ThinkingLevel::Low)
            .map(String::as_str),
        Some("low")
    );
    assert!(
        !reasoning
            .wire_values
            .contains_key(&ThinkingLevel::Off)
    );
    assert!(!reasoning.force_adaptive_thinking);
}

#[test]
fn deepseek_flash_inherits_low_while_pro_omits_it() {
    for (model_id, has_low) in [
        ("deepseek-flash", true),
        ("deepseek-v4.1-flash", true),
        ("deepseek-v4-pro", false),
    ] {
        let model = ModelConfig::new(model_id, "DeepSeek");
        let reasoning = model_reasoning("deepseek", &model, Protocol::OpenAiCompletions);
        assert_eq!(
            reasoning.levels.contains(&ThinkingLevel::Low),
            has_low,
            "{model_id}"
        );
        assert_eq!(
            reasoning
                .wire_values
                .get(&ThinkingLevel::Low)
                .map(String::as_str),
            has_low.then_some("low"),
            "{model_id}"
        );
        assert!(
            reasoning.levels.contains(&ThinkingLevel::High),
            "{model_id}"
        );
    }
}

#[test]
fn disabled_reasoning_has_no_levels() {
    let model = ModelConfig::new("deepseek-v4-flash", "DeepSeek")
        .with_reasoning_efforts(ReasoningEfforts::Disabled);
    let reasoning = model_reasoning("deepseek", &model, Protocol::OpenAiCompletions);
    assert!(reasoning.levels.is_empty());
    assert!(reasoning.wire_values.is_empty());
}

#[test]
fn explicit_efforts_and_anthropic_adaptive_flag() {
    let mut efforts = BTreeMap::new();
    efforts.insert(ThinkingLevel::Off, None);
    efforts.insert(ThinkingLevel::Low, Some("low".to_owned()));
    efforts.insert(ThinkingLevel::High, Some("high".to_owned()));
    let model = ModelConfig::new("claude-sonnet-5", "Claude")
        .with_reasoning_efforts(ReasoningEfforts::Explicit(efforts));
    let reasoning = model_reasoning("custom", &model, Protocol::AnthropicMessages);
    assert_eq!(
        reasoning.levels,
        vec![ThinkingLevel::Off, ThinkingLevel::Low, ThinkingLevel::High]
    );
    assert_eq!(
        reasoning
            .wire_values
            .get(&ThinkingLevel::High)
            .map(String::as_str),
        Some("high")
    );
    assert!(reasoning.force_adaptive_thinking);
}

#[test]
fn catalog_inheritance_uses_common_levels_and_wire_values() {
    let model = ModelConfig::new("claude-sonnet-4-5", "Claude");
    let reasoning = model_reasoning("anthropic", &model, Protocol::AnthropicMessages);
    assert!(reasoning.levels.contains(&ThinkingLevel::Off));
    assert!(reasoning.levels.contains(&ThinkingLevel::High));
    assert!(!reasoning.force_adaptive_thinking);
}

#[test]
fn config_validation_rejects_duplicate_headers_and_bad_efforts() {
    let config = ProviderConfig::new(
        "test",
        "https://example.invalid/v1".parse().unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_headers(vec![
        ("X-Test".to_owned(), "one".to_owned()),
        ("x-test".to_owned(), "two".to_owned()),
    ]);
    assert!(matches!(
        config.validate(),
        Err(ProviderError::InvalidConfig { .. })
    ));

    let mut efforts = BTreeMap::new();
    efforts.insert(ThinkingLevel::Off, None);
    let config = ProviderConfig::new(
        "test",
        "https://example.invalid/v1".parse().unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_models(vec![
        ModelConfig::new("model", "Model")
            .with_reasoning_efforts(ReasoningEfforts::Explicit(efforts)),
    ]);
    assert!(matches!(
        config.validate(),
        Err(ProviderError::InvalidConfig { .. })
    ));
}

#[test]
fn quote_total_matches_master_semantics() {
    assert_eq!(quote_total("¥2.50", ""), Some(2.5));
    assert_eq!(quote_total("约 12 元", ""), Some(12.0));
    assert_eq!(quote_total("1,234.50 元", ""), Some(1234.5));
    assert_eq!(quote_total("2", "单价 / 张"), None);
    assert_eq!(quote_total("2", "预计总价"), Some(2.0));
    assert_eq!(quote_total("0.123456789012345678901234", ""), None);
}

#[test]
fn video_ratios_follow_duration_resolution_mapping() {
    let mappings = vec![VideoRatioMapping::new(
        vec![5.0],
        vec!["480p".to_owned(), "720p".to_owned()],
        Some(vec!["16:9".to_owned(), "9:16".to_owned()]),
    )];
    assert_eq!(
        video_ratios(&mappings, Some(5.0), Some("720p")),
        vec!["16:9", "9:16"]
    );
    assert_eq!(
        video_ratios(&mappings, Some(10.0), Some("720p")),
        Vec::<String>::new()
    );
    assert_eq!(
        video_ratios(&[], None, None),
        vec!["16:9", "9:16", "1:1", "4:3", "3:4"]
    );
}

#[test]
fn legacy_provider_config_round_trips_unknown_fields() {
    let value = serde_json::json!({
        "id": "legacy",
        "label": "Legacy",
        "apiUrl": "https://example.invalid/v1",
        "apiKey": "secret",
        "headers": { "X-Test": "one" },
        "protocol": "openai-completions",
        "maxRequestBytes": 1024,
        "maxRequestImageBytes": 512,
        "models": [{
            "id": "model-1",
            "label": "Model",
            "contextWindow": 1000,
            "maxOutputTokens": 100,
            "reasoningEfforts": false,
            "futureField": { "kept": true }
        }],
        "futureProviderField": "kept"
    });
    let (config, secret) = provider_config_from_value(&value).unwrap();
    assert_eq!(config.id, "legacy");
    assert_eq!(config.label, "Legacy");
    assert_eq!(
        config.headers,
        vec![("X-Test".to_owned(), "one".to_owned())]
    );
    assert_eq!(config.max_request_bytes, Some(1024));
    assert_eq!(config.models[0].extra["futureField"]["kept"], true);
    assert_eq!(config.extra["futureProviderField"], "kept");
    assert!(matches!(
        config.models[0].reasoning_efforts,
        ReasoningEfforts::Disabled
    ));
    assert_eq!(secret.expose(), "secret");
}
