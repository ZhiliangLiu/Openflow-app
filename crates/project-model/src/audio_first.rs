use std::collections::BTreeMap;
use std::ops::Range;

use roxmltree::Document;
use serde::{Deserialize, Serialize};

use crate::contracts::{Diagnostic, DiagnosticCode, Severity, SymbolId};
use crate::schema::escape_xml_attribute;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceBinding {
    pub provider: String,
    pub voice_id: String,
    pub reference_audio: Option<String>,
    pub speech_rate: f32,
    pub pitch_semitones: f32,
    pub emotion_default: Option<String>,
}

impl Default for VoiceBinding {
    fn default() -> Self {
        Self {
            provider: String::new(),
            voice_id: String::new(),
            reference_audio: None,
            speech_rate: 1.0,
            pitch_semitones: 0.0,
            emotion_default: None,
        }
    }
}

impl VoiceBinding {
    pub fn to_xml_tag(&self) -> String {
        let speech_rate = if self.speech_rate.is_finite() {
            self.speech_rate.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let pitch_semitones = if self.pitch_semitones.is_finite() {
            self.pitch_semitones.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let mut tag = format!(
            "<voice provider=\"{}\" voice-id=\"{}\" speech-rate=\"{:.2}\" pitch-semitones=\"{:.1}\"",
            escape_xml_attribute(&self.provider),
            escape_xml_attribute(&self.voice_id),
            speech_rate,
            pitch_semitones,
        );
        if let Some(ref_audio) = self.reference_audio.as_deref()
            && !ref_audio.is_empty()
        {
            tag.push_str(&format!(
                " reference-audio=\"{}\"",
                escape_xml_attribute(ref_audio)
            ));
        }
        if let Some(emotion) = self.emotion_default.as_deref()
            && !emotion.is_empty()
        {
            tag.push_str(&format!(
                " emotion-default=\"{}\"",
                escape_xml_attribute(emotion)
            ));
        }
        tag.push_str("/>");
        tag
    }

    pub fn parse_from_entity_xml(xml: &str) -> Result<Option<Self>, Diagnostic> {
        let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
        let doc = Document::parse(xml).map_err(|_| {
            Diagnostic::new(
                DiagnosticCode::new("project_model.voice.invalid_xml"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("voice")
            .with_expected("valid XML")
        })?;

        let Some(node) = doc.descendants().find(|n| n.has_tag_name("voice")) else {
            return Ok(None);
        };

        let provider = node.attribute("provider").unwrap_or("").trim().to_string();
        let voice_id = node.attribute("voice-id").unwrap_or("").trim().to_string();
        if provider.is_empty() || voice_id.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.voice.missing_attributes"),
                Severity::Error,
                node.range(),
                String::new(),
            )
            .with_field("voice")
            .with_expected("non-empty provider and voice-id attributes"));
        }

        let speech_rate = node
            .attribute("speech-rate")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(1.0)
            .clamp(0.5, 2.0);
        let pitch_semitones = node
            .attribute("pitch-semitones")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(-12.0, 12.0);

        Ok(Some(Self {
            provider,
            voice_id,
            reference_audio: node
                .attribute("reference-audio")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            speech_rate,
            pitch_semitones,
            emotion_default: node
                .attribute("emotion-default")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueLine {
    pub index: usize,
    pub shot_heading: String,
    pub speaker_id: String,
    pub text: String,
    pub byte_range: Range<usize>,
}

pub fn extract_dialogue_lines(markdown: &str) -> Vec<DialogueLine> {
    let mut lines = Vec::new();
    let mut current_shot = "Shot 1".to_string();
    let mut offset = 0usize;

    for raw_line in markdown.split_inclusive('\n') {
        let line_len = raw_line.len();
        let trimmed = raw_line.trim();

        if trimmed.starts_with('#') {
            let heading = trimmed.trim_start_matches('#').trim();
            if !heading.is_empty() {
                current_shot = heading.to_string();
            }
            offset += line_len;
            continue;
        }

        let stripped = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .unwrap_or(trimmed)
            .trim_start();

        if let Some(after_open) = stripped.strip_prefix("@{")
            && let Some(close_idx) = after_open.find('}')
        {
            let speaker_raw = after_open[..close_idx].trim();
            let speaker_root = speaker_raw.split(['/', '#']).next().unwrap_or("").trim();
            let rest = after_open[close_idx + 1..].trim_start();
            let dialogue_text = rest
                .strip_prefix(':')
                .or_else(|| rest.strip_prefix('：'))
                .map(str::trim);

            if let Some(text) = dialogue_text
                && !text.is_empty()
                && SymbolId::parse(speaker_root).is_ok()
            {
                lines.push(DialogueLine {
                    index: lines.len(),
                    shot_heading: current_shot.clone(),
                    speaker_id: speaker_root.to_string(),
                    text: text.to_string(),
                    byte_range: offset..(offset + line_len),
                });
            }
        }

        offset += line_len;
    }

    lines
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedCaption {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker_id: Option<String>,
    pub text: String,
}

pub fn format_srt(captions: &[TimedCaption]) -> String {
    let mut out = String::new();
    for (i, cap) in captions.iter().enumerate() {
        let end = cap.end_ms.max(cap.start_ms.saturating_add(1));
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            format_srt_timestamp(cap.start_ms),
            format_srt_timestamp(end),
            cap.text.trim()
        ));
    }
    out
}

fn format_srt_timestamp(ms: u64) -> String {
    let hours = ms / 3_600_000;
    let minutes = (ms % 3_600_000) / 60_000;
    let seconds = (ms % 60_000) / 1000;
    let millis = ms % 1000;
    format!("{hours:02}:{minutes:02}:{seconds:02},{millis:03}")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShotDurationEstimate {
    pub shot_heading: String,
    pub line_count: usize,
    pub speech_duration_ms: u64,
    pub recommended_video_duration_ms: u64,
    pub used_measured_audio: bool,
}

pub fn estimate_shot_durations(
    lines: &[DialogueLine],
    measured_audio_ms: &BTreeMap<usize, u64>,
    padding_ms: u64,
    min_shot_ms: u64,
    max_shot_ms: u64,
) -> Vec<ShotDurationEstimate> {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: BTreeMap<String, Vec<&DialogueLine>> = BTreeMap::new();
    for line in lines {
        if !grouped.contains_key(&line.shot_heading) {
            order.push(line.shot_heading.clone());
        }
        grouped
            .entry(line.shot_heading.clone())
            .or_default()
            .push(line);
    }

    let safe_max = max_shot_ms.max(min_shot_ms);
    let mut results = Vec::with_capacity(order.len());
    for heading in order {
        let shot_lines = &grouped[&heading];
        let mut speech_ms = 0u64;
        let mut all_measured = !shot_lines.is_empty();
        for line in shot_lines {
            if let Some(&dur) = measured_audio_ms.get(&line.index) {
                speech_ms = speech_ms.saturating_add(dur);
            } else {
                all_measured = false;
                speech_ms = speech_ms.saturating_add(estimate_line_speech_ms(&line.text));
            }
        }
        let recommended = speech_ms
            .saturating_add(padding_ms)
            .clamp(min_shot_ms, safe_max);
        results.push(ShotDurationEstimate {
            shot_heading: heading,
            line_count: shot_lines.len(),
            speech_duration_ms: speech_ms,
            recommended_video_duration_ms: recommended,
            used_measured_audio: all_measured,
        });
    }
    results
}

pub fn estimate_line_speech_ms(text: &str) -> u64 {
    let mut cjk_chars = 0u64;
    let mut other_chars = 0u64;
    for ch in text.chars() {
        if ch.is_whitespace() || ch.is_ascii_punctuation() {
            continue;
        }
        if ('\u{4E00}'..='\u{9FFF}').contains(&ch)
            || ('\u{3040}'..='\u{30FF}').contains(&ch)
            || ('\u{AC00}'..='\u{D7AF}').contains(&ch)
        {
            cjk_chars += 1;
        } else {
            other_chars += 1;
        }
    }
    cjk_chars
        .saturating_mul(240)
        .saturating_add(other_chars.saturating_mul(70))
        .max(600)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_binding_roundtrips_xml() {
        let binding = VoiceBinding {
            provider: "minimax".into(),
            voice_id: "male_calm_01".into(),
            reference_audio: Some("media/imports/ref_voice.wav".into()),
            speech_rate: 1.05,
            pitch_semitones: -1.5,
            emotion_default: Some("calm".into()),
        };
        let xml = format!(
            "<entity id=\"char_lin\" kind=\"character\">{}</entity>",
            binding.to_xml_tag()
        );
        let parsed = VoiceBinding::parse_from_entity_xml(&xml)
            .expect("valid xml")
            .expect("voice present");
        assert_eq!(parsed.provider, "minimax");
        assert_eq!(parsed.voice_id, "male_calm_01");
        assert!((parsed.speech_rate - 1.05).abs() < 0.01);
        assert!((parsed.pitch_semitones + 1.5).abs() < 0.1);
    }

    #[test]
    fn dialogue_extraction_srt_and_duration_estimation() {
        let md = "\
# Shot 1
@{char_lin}：雨还没停，我们走吧。
- @{char_mei}: 再等三秒钟。

# Shot 2
@{char_lin}: Ready now.
";
        let lines = extract_dialogue_lines(md);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].speaker_id, "char_lin");
        assert_eq!(lines[1].speaker_id, "char_mei");
        assert_eq!(lines[2].shot_heading, "Shot 2");

        let mut measured = BTreeMap::new();
        measured.insert(0, 2200);
        measured.insert(1, 1500);
        let estimates = estimate_shot_durations(&lines, &measured, 600, 2000, 10000);
        assert_eq!(estimates.len(), 2);
        assert_eq!(estimates[0].speech_duration_ms, 3700);
        assert_eq!(estimates[0].recommended_video_duration_ms, 4300);
        assert!(estimates[0].used_measured_audio);
        assert!(!estimates[1].used_measured_audio);

        let srt = format_srt(&[TimedCaption {
            start_ms: 0,
            end_ms: 2200,
            speaker_id: Some("char_lin".into()),
            text: "雨还没停，我们走吧。".into(),
        }]);
        assert!(srt.contains("00:00:00,000 --> 00:00:02,200"));
    }
}
