use serde::{Deserialize, Serialize};

use crate::contracts::{MediaType, ModelParameterSchema, PromptSlotSyntax};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoPromptFormat {
    MinimaxH3,
    GeminiOmni,
    Seedance,
    #[default]
    Generic,
}

impl VideoPromptFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MinimaxH3 => "minimax-h3",
            Self::GeminiOmni => "gemini-omni",
            Self::Seedance => "seedance",
            Self::Generic => "generic",
        }
    }

    fn from_names(family: &str, model: &str, provider: &str) -> Self {
        for name in [format!("{family} {model}"), provider.to_owned()] {
            let name = name.to_lowercase();
            let matches = |needles: &[&str]| needles.iter().any(|needle| name.contains(needle));
            if matches(&["gemini-omni", "gemini_omni"]) {
                return Self::GeminiOmni;
            }
            if matches(&["seedance"]) {
                return Self::Seedance;
            }
            if matches(&["minimax", "hailuo", "h3"]) {
                return Self::MinimaxH3;
            }
            if matches(&["veo", "kling"]) {
                return Self::Generic;
            }
        }
        Self::Generic
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptLanguage {
    #[serde(rename = "en")]
    English,
    #[default]
    #[serde(rename = "project")]
    Project,
}

impl PromptLanguage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Project => "project",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReferenceExpansion {
    EnglishAnchor,
    #[default]
    Description,
}

impl ReferenceExpansion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EnglishAnchor => "english-anchor",
            Self::Description => "description",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServerRewrite {
    None,
    #[default]
    Unknown,
    Optional,
    Always,
}

impl ServerRewrite {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unknown => "unknown",
            Self::Optional => "optional",
            Self::Always => "always",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct PromptPolicy {
    pub format: VideoPromptFormat,
    pub language: PromptLanguage,
    pub reference_expansion: ReferenceExpansion,
    pub server_rewrite: ServerRewrite,
}

impl PromptPolicy {
    pub fn new(
        format: VideoPromptFormat,
        language: PromptLanguage,
        reference_expansion: ReferenceExpansion,
        server_rewrite: ServerRewrite,
    ) -> Self {
        Self {
            format,
            language,
            reference_expansion,
            server_rewrite,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct EffectivePromptPolicy {
    pub policy: PromptPolicy,
    pub declared: bool,
}

impl ModelParameterSchema {
    pub fn with_prompt_policy(mut self, policy: PromptPolicy) -> Self {
        self.prompt_policy = Some(policy);
        self
    }

    pub fn effective_prompt_policy(&self) -> Option<EffectivePromptPolicy> {
        if self.media_type != MediaType::Video {
            return None;
        }
        if let Some(policy) = self.prompt_policy {
            return Some(EffectivePromptPolicy {
                policy,
                declared: true,
            });
        }
        let format =
            VideoPromptFormat::from_names(&self.family, &self.model, &self.provider_id);
        let names_h3 = format!("{} {}", self.family, self.model)
            .to_lowercase()
            .contains("h3");
        let language = match format {
            VideoPromptFormat::GeminiOmni => PromptLanguage::English,
            VideoPromptFormat::MinimaxH3 if names_h3 => PromptLanguage::English,
            VideoPromptFormat::MinimaxH3
            | VideoPromptFormat::Seedance
            | VideoPromptFormat::Generic => PromptLanguage::Project,
        };
        let syntax = self.effective_prompt_slot_syntax();
        let reference_expansion = if syntax == PromptSlotSyntax::picture_tag()
            || syntax == PromptSlotSyntax::semantic_omit()
        {
            ReferenceExpansion::EnglishAnchor
        } else {
            ReferenceExpansion::Description
        };
        Some(EffectivePromptPolicy {
            policy: PromptPolicy::new(
                format,
                language,
                reference_expansion,
                ServerRewrite::Unknown,
            ),
            declared: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        PromptLanguage, PromptPolicy, ReferenceExpansion, ServerRewrite, VideoPromptFormat,
    };
    use crate::contracts::{MediaType, ModelParameterSchema, PromptSlotSyntax};

    fn video(family: &str, model: &str, provider: &str) -> ModelParameterSchema {
        ModelParameterSchema::new(provider, model, family, MediaType::Video)
    }

    #[test]
    fn prompt_policy_accepts_only_the_documented_values() {
        let policy: PromptPolicy = serde_json::from_value(json!({
            "format": "minimax-h3",
            "language": "en",
            "referenceExpansion": "english-anchor",
            "serverRewrite": "none"
        }))
        .expect("policy");
        assert_eq!(
            policy,
            PromptPolicy::new(
                VideoPromptFormat::MinimaxH3,
                PromptLanguage::English,
                ReferenceExpansion::EnglishAnchor,
                ServerRewrite::None,
            )
        );
        let valid = json!({
            "format": "generic",
            "language": "project",
            "referenceExpansion": "description",
            "serverRewrite": "optional"
        });
        for (field, values) in [
            (
                "format",
                &["minimax-h3", "gemini-omni", "seedance", "generic"][..],
            ),
            ("language", &["en", "project"]),
            ("referenceExpansion", &["english-anchor", "description"]),
            ("serverRewrite", &["none", "unknown", "optional", "always"]),
        ] {
            for value in values {
                let mut document = valid.clone();
                document[field] = json!(value);
                assert!(
                    serde_json::from_value::<PromptPolicy>(document).is_ok(),
                    "{field}={value}"
                );
            }
            let mut unknown = valid.clone();
            unknown[field] = json!("other");
            assert!(
                serde_json::from_value::<PromptPolicy>(unknown).is_err(),
                "{field}"
            );
            let mut missing = valid.clone();
            missing
                .as_object_mut()
                .expect("policy object")
                .remove(field);
            assert!(
                serde_json::from_value::<PromptPolicy>(missing).is_err(),
                "{field}"
            );
        }
        let mut extra = valid;
        extra["promptLimit"] = json!(4000);
        assert!(serde_json::from_value::<PromptPolicy>(extra).is_err());
    }

    #[test]
    fn a_declared_policy_wins_over_the_model_name_and_the_slot_syntax() {
        let declared = PromptPolicy::new(
            VideoPromptFormat::MinimaxH3,
            PromptLanguage::English,
            ReferenceExpansion::EnglishAnchor,
            ServerRewrite::None,
        );
        for schema in [
            video("studio", "night-shift", "lab"),
            video("seedance", "seedance-2.0", "gemini-omni-gateway"),
        ] {
            let effective = schema
                .with_prompt_slot_syntax(PromptSlotSyntax::ref_brace())
                .with_prompt_policy(declared)
                .effective_prompt_policy()
                .expect("video policy");
            assert!(effective.declared);
            assert_eq!(effective.policy, declared);
        }
        let generic = PromptPolicy::default();
        let effective = video("minimax-h3", "MiniMax-H3", "minimax")
            .with_prompt_policy(generic)
            .effective_prompt_policy()
            .expect("video policy");
        assert_eq!(effective.policy, generic);
    }

    #[test]
    fn undeclared_models_fall_back_to_their_names_and_stay_undeclared() {
        use PromptLanguage::{English, Project};
        use ReferenceExpansion::{Description, EnglishAnchor};
        use VideoPromptFormat::{GeminiOmni, Generic, MinimaxH3, Seedance};

        for (family, model, provider, format, language, expansion) in [
            ("minimax-h3", "MiniMax-H3", "studio", MinimaxH3, English, EnglishAnchor),
            ("", "hailuo-02", "studio", MinimaxH3, Project, EnglishAnchor),
            ("", "video-01", "minimax", MinimaxH3, Project, EnglishAnchor),
            ("", "gemini-omni-1.2-flash", "google", GeminiOmni, English, EnglishAnchor),
            ("gemini_omni", "omni", "minimax-gateway", GeminiOmni, English, EnglishAnchor),
            ("", "Seedance-2.0", "studio", Seedance, Project, Description),
            ("veo", "veo-3.1", "google", Generic, Project, EnglishAnchor),
            ("veo", "veo-3.1", "minimax-gateway", Generic, Project, EnglishAnchor),
            ("", "kling-v3", "seedance-studio", Generic, Project, Description),
            ("", "", "", Generic, Project, Description),
        ] {
            let effective = video(family, model, provider)
                .effective_prompt_policy()
                .expect("video policy");
            assert!(!effective.declared, "{family} {model} {provider}");
            assert_eq!(
                effective.policy,
                PromptPolicy::new(format, language, expansion, ServerRewrite::Unknown),
                "{family} {model} {provider}"
            );
        }
        for media_type in [MediaType::Image, MediaType::Audio] {
            assert_eq!(
                ModelParameterSchema::new("minimax", "MiniMax-H3", "minimax-h3", media_type)
                    .effective_prompt_policy(),
                None
            );
        }
    }
}
