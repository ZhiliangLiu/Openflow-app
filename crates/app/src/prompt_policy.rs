use std::ops::Range;

use project_model::{
    CompilePlan, Diagnostic, DiagnosticCode, InputRole, PromptMetadata, PromptReferenceText,
    Severity, scan_references,
};
use providers::{EffectivePromptPolicy, PromptLanguage, ReferenceExpansion, VideoPromptFormat};

use crate::model_capability::{SPEECH_CUES, parse_seconds};

pub(crate) const LANGUAGE: DiagnosticCode = DiagnosticCode::new("project_model.prompt.language");
pub(crate) const ASSET_LANGUAGE: DiagnosticCode =
    DiagnosticCode::new("project_model.prompt.asset_language");
pub(crate) const FRAME_LINE: DiagnosticCode =
    DiagnosticCode::new("project_model.prompt.frame_line");
pub(crate) const KEY_ORDER: DiagnosticCode = DiagnosticCode::new("project_model.prompt.key_order");
pub(crate) const MARKUP: DiagnosticCode = DiagnosticCode::new("project_model.prompt.markup");
pub(crate) const TOO_LONG: DiagnosticCode = DiagnosticCode::new("project_model.prompt.too_long");

pub(crate) const FIRST_FRAME_SENTENCE: &str = "For the target video, at 0.00 seconds into the target video, <Picture 1> (from [Shot 1]) is fully referenced.";
pub(crate) const BOTH_FRAMES_SENTENCE: &str = "How the reference pictures align with the target video — Picture 1 (from Shot 1) aligns with the 0.00-second mark of the target video; Picture 2 (from Shot N) aligns with the S.SS-second mark of the target video.";
pub(crate) const LAST_FRAME_SENTENCE: &str = "How the reference pictures align with the target video — <Picture 1> (from [Shot N]) aligns with the S.SS-second mark of the target video.";
pub(crate) const FRAME_SENTENCE_OPENINGS: [&str; 2] = [
    "For the target video, at 0.00 seconds into the target video",
    "How the reference pictures align with the target video",
];
pub(crate) const REFERENCE_KEYS: [&str; 6] = [
    "subject_definitions",
    "summary",
    "retention_analysis",
    "detailed_description",
    "overall_soundscape",
    "non_diegetic_music",
];
pub(crate) const PLAIN_KEYS: [&str; 3] = [
    "integrated_multimodal_description",
    "overall_soundscape",
    "non_diegetic_music",
];
pub(crate) const QUOTATION_MARKS: [(&str, &str); 5] = [
    ("<d>", "</d>"),
    ("\"", "\""),
    ("“", "”"),
    ("「", "」"),
    ("『", "』"),
];
const DIALOGUE_LANGUAGES: [&str; 11] = [
    "Chinese", "English", "French", "German", "Italian", "Japanese", "Korean", "Portuguese",
    "Russian", "Spanish", "Arabic",
];
const VISIBLE_TEXT_CUES: [&str; 16] = [
    "read", "sign", "text", "caption", "title", "label", "written", "写着", "字样", "灯牌", "招牌",
    "牌子", "标语", "字幕", "标题", "文字",
];
const FINAL_SHOT_PLACEHOLDER: &str = "Shot N";
const DURATION_PLACEHOLDER: &str = "S.SS";
const COLAB_PROVIDER_ID: &str = "colab";
const COLAB_MAXIMUM_CHARACTERS: usize = 4_000;
const ENGLISH_BODY: &str = "English prose, with other languages only in <d>[Chinese] ...</d> or quoted dialogue and on-screen text";
const KEPT_LANGUAGE_ADVICE: &str = "The user chose to send this wording untranslated, so keep its language.";
const SENT_LANGUAGE_ADVICE: &str = "The text is sent as written. Write a new or fully rewritten prompt in English. For a smaller edit do not translate the existing text to pass this check: the user can turn on `Translate video prompts to English before sending` or `Keep my wording in its original language` below the prompt, or ask for an English version.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptOrigin {
    Proposal,
    CheckedDraft,
    Legacy,
}

impl PromptOrigin {
    pub(crate) fn of(metadata: &PromptMetadata) -> Self {
        if metadata.is_checked() {
            Self::CheckedDraft
        } else {
            Self::Legacy
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PromptPolicyInput<'a> {
    pub(crate) effective: EffectivePromptPolicy,
    pub(crate) origin: PromptOrigin,
    pub(crate) keeps_language: bool,
    pub(crate) translates_before_send: bool,
    pub(crate) prompt: &'a str,
    pub(crate) first_frame: bool,
    pub(crate) last_frame: bool,
    pub(crate) has_references: bool,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) spoken_lines: &'a [String],
    pub(crate) reference_texts: &'a [PromptReferenceText],
    pub(crate) rendered: Option<&'a str>,
    pub(crate) maximum_characters: Option<usize>,
}

impl PromptPolicyInput<'_> {
    fn structure_severity(&self) -> Severity {
        match self.origin {
            PromptOrigin::Proposal => Severity::Error,
            PromptOrigin::CheckedDraft if self.effective.declared => Severity::Error,
            PromptOrigin::CheckedDraft | PromptOrigin::Legacy => Severity::Warning,
        }
    }

    fn key_severity(&self) -> Severity {
        if self.effective.declared {
            self.structure_severity()
        } else {
            Severity::Warning
        }
    }

    fn language_severity(&self) -> Severity {
        if self.keeps_language {
            Severity::Warning
        } else {
            self.structure_severity()
        }
    }

    fn language_advice(&self) -> &'static str {
        if self.keeps_language {
            KEPT_LANGUAGE_ADVICE
        } else {
            SENT_LANGUAGE_ADVICE
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PromptPolicyFacts {
    pub(crate) first_frame: bool,
    pub(crate) last_frame: bool,
    pub(crate) has_references: bool,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) spoken_lines: Vec<String>,
    pub(crate) maximum_characters: Option<usize>,
}

impl PromptPolicyFacts {
    pub(crate) fn input<'a>(
        &'a self,
        effective: EffectivePromptPolicy,
        origin: PromptOrigin,
        prompt: &'a str,
        rendered: &'a str,
    ) -> PromptPolicyInput<'a> {
        PromptPolicyInput {
            effective,
            origin,
            keeps_language: false,
            translates_before_send: false,
            prompt,
            first_frame: self.first_frame,
            last_frame: self.last_frame,
            has_references: self.has_references,
            duration_seconds: self.duration_seconds,
            spoken_lines: &self.spoken_lines,
            reference_texts: &[],
            rendered: Some(rendered),
            maximum_characters: self.maximum_characters,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PromptPolicyFinding {
    pub(crate) code: DiagnosticCode,
    pub(crate) severity: Severity,
    pub(crate) message: String,
    pub(crate) field: String,
    pub(crate) expected: String,
    pub(crate) value: Option<String>,
    pub(crate) prompt_range: Option<Range<usize>>,
    pub(crate) reference_range: Option<Range<usize>>,
}

impl PromptPolicyFinding {
    fn new(
        code: DiagnosticCode,
        severity: Severity,
        message: impl Into<String>,
        expected: impl Into<String>,
    ) -> Self {
        Self {
            code,
            severity,
            message: message.into(),
            field: "prompt".to_owned(),
            expected: expected.into(),
            value: None,
            prompt_range: None,
            reference_range: None,
        }
    }

    fn at(mut self, prompt: &str, range: Range<usize>) -> Self {
        self.value = prompt.get(range.clone()).map(str::to_owned);
        self.prompt_range = Some(range);
        self
    }

    fn from_reference(mut self, reference: &PromptReferenceText, value: &str) -> Self {
        self.field = reference.address().to_owned();
        self.value = Some(value.to_owned());
        self.reference_range = Some(reference.range().clone());
        self
    }

    pub(crate) fn into_diagnostic(self, range: Range<usize>, revision: &str) -> Diagnostic {
        let range = self.reference_range.unwrap_or(range);
        let diagnostic = Diagnostic::new(self.code, self.severity, range, revision)
            .with_field(self.field)
            .with_expected(self.expected);
        match self.value {
            Some(value) => diagnostic.with_value(value),
            None => diagnostic,
        }
    }
}

pub(crate) fn is_prompt_policy_code(code: DiagnosticCode) -> bool {
    [
        LANGUAGE,
        ASSET_LANGUAGE,
        FRAME_LINE,
        KEY_ORDER,
        MARKUP,
        TOO_LONG,
    ]
    .contains(&code)
}

pub(crate) fn known_duration(explicit: Option<&str>, default: Option<&str>) -> Option<f64> {
    explicit
        .or(default)
        .and_then(parse_seconds)
        .filter(|seconds| *seconds > 0.0)
}

pub(crate) fn maximum_prompt_characters(provider: &str) -> Option<usize> {
    (provider == COLAB_PROVIDER_ID).then_some(COLAB_MAXIMUM_CHARACTERS)
}

pub(crate) fn uses_frame_sentences(effective: EffectivePromptPolicy) -> bool {
    effective.policy.format == VideoPromptFormat::MinimaxH3 && has_fixed_layout(effective)
}

fn has_fixed_layout(effective: EffectivePromptPolicy) -> bool {
    match effective.policy.format {
        VideoPromptFormat::MinimaxH3 | VideoPromptFormat::GeminiOmni => {
            effective.declared || effective.policy.language == PromptLanguage::English
        }
        VideoPromptFormat::Seedance | VideoPromptFormat::Generic => false,
    }
}

pub(crate) fn is_frame_role(role: InputRole) -> bool {
    matches!(role, InputRole::FirstFrame | InputRole::LastFrame)
}

pub(crate) fn plan_has_references(plan: &CompilePlan) -> bool {
    plan.slots().iter().any(|slot| !is_frame_role(slot.role()))
}

pub(crate) fn check_prompt_policy(input: &PromptPolicyInput<'_>) -> Vec<PromptPolicyFinding> {
    if input.prompt.trim().is_empty() && input.structure_severity() != Severity::Error {
        return Vec::new();
    }
    let policy = input.effective.policy;
    let mut findings = Vec::new();
    if uses_frame_sentences(input.effective) {
        findings.extend(frame_line_finding(input));
    }
    if policy.format == VideoPromptFormat::MinimaxH3 {
        findings.extend(key_order_finding(input));
    }
    if has_fixed_layout(input.effective) {
        findings.extend(markup_findings(input));
    }
    if policy.language == PromptLanguage::English && !input.translates_before_send {
        findings.extend(author_language_finding(input));
    }
    findings.extend(reference_language_findings(input));
    if !input.translates_before_send {
        findings.extend(length_finding(input));
    }
    findings
}

fn frame_line_finding(input: &PromptPolicyInput<'_>) -> Option<PromptPolicyFinding> {
    let prompt = input.prompt;
    let severity = input.structure_severity();
    let sentence = match (input.first_frame, input.last_frame) {
        (true, true) => BOTH_FRAMES_SENTENCE,
        (true, false) => FIRST_FRAME_SENTENCE,
        (false, true) => LAST_FRAME_SENTENCE,
        (false, false) => {
            let (start, opening) = FRAME_SENTENCE_OPENINGS
                .iter()
                .find_map(|opening| prompt.find(opening).map(|start| (start, opening)))?;
            return Some(
                PromptPolicyFinding::new(
                    FRAME_LINE,
                    severity,
                    "The prompt has a frame alignment line, but the node has no first-frame or last-frame input. Remove the line.",
                    "no frame alignment line",
                )
                .at(prompt, start..start + opening.len()),
            );
        }
    };
    let sentence = fill_known_frame_values(input, sentence);
    let mut lines = prompt.lines();
    let first_line = lines.next().unwrap_or_default();
    let followed_by_blank_line = lines.next().is_some_and(|line| line.trim().is_empty());
    if followed_by_blank_line && fills_frame_sentence(first_line.trim_end(), &sentence) {
        return None;
    }
    let has_placeholder = [FINAL_SHOT_PLACEHOLDER, DURATION_PLACEHOLDER]
        .iter()
        .any(|placeholder| sentence.contains(placeholder));
    let replacement = if has_placeholder {
        " Replace N with the number of the final shot and S.SS with the exact duration in seconds."
    } else {
        ""
    };
    Some(PromptPolicyFinding::new(
        FRAME_LINE,
        severity,
        format!(
            "The node has a frame input, so the prompt must start with this sentence, followed by one empty line: {sentence}{replacement}"
        ),
        sentence,
    ))
}

fn fill_known_frame_values(input: &PromptPolicyInput<'_>, sentence: &str) -> String {
    let mut filled = sentence.to_owned();
    if let Some(shot) = final_shot(input.prompt) {
        filled = filled.replace(FINAL_SHOT_PLACEHOLDER, &format!("Shot {shot}"));
    }
    if let Some(seconds) = input.duration_seconds {
        filled = filled.replace(DURATION_PLACEHOLDER, &format!("{seconds:.2}"));
    }
    filled
}

fn final_shot(prompt: &str) -> Option<u32> {
    prompt
        .lines()
        .filter(|line| {
            !FRAME_SENTENCE_OPENINGS
                .iter()
                .any(|opening| line.starts_with(opening))
        })
        .flat_map(|line| line.split("[Shot ").skip(1))
        .filter_map(|rest| rest.split_once(']')?.0.parse().ok())
        .max()
}

fn fills_frame_sentence(line: &str, sentence: &str) -> bool {
    if let Some((before, after)) = sentence.split_once(FINAL_SHOT_PLACEHOLDER) {
        return line
            .strip_prefix(before)
            .and_then(|line| line.strip_prefix("Shot "))
            .and_then(without_leading_digits)
            .is_some_and(|line| fills_frame_sentence(line, after));
    }
    if let Some((before, after)) = sentence.split_once(DURATION_PLACEHOLDER) {
        return line
            .strip_prefix(before)
            .and_then(without_leading_digits)
            .and_then(|line| line.strip_prefix('.'))
            .and_then(|line| {
                let end = without_leading_digits(line)?;
                (line.len() - end.len() == 2).then_some(end)
            })
            .is_some_and(|line| fills_frame_sentence(line, after));
    }
    line == sentence
}

fn without_leading_digits(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches(|character: char| character.is_ascii_digit());
    (rest.len() < text.len()).then_some(rest)
}

fn key_order_finding(input: &PromptPolicyInput<'_>) -> Option<PromptPolicyFinding> {
    let expected: &[&str] = if input.has_references && !input.first_frame && !input.last_frame {
        &REFERENCE_KEYS
    } else {
        &PLAIN_KEYS
    };
    let found = input
        .prompt
        .lines()
        .filter_map(|line| {
            let (key, _) = line.split_once(':')?;
            REFERENCE_KEYS
                .iter()
                .chain(&PLAIN_KEYS)
                .copied()
                .find(|known| *known == key.trim())
        })
        .collect::<Vec<_>>();
    (found != expected).then(|| {
        PromptPolicyFinding::new(
            KEY_ORDER,
            input.key_severity(),
            "The top-level keys do not match the node's inputs: reference inputs take six keys; no references, or a frame input, take three.",
            expected.join(", "),
        )
    })
}

fn markup_findings(input: &PromptPolicyInput<'_>) -> Vec<PromptPolicyFinding> {
    let mut findings = Vec::new();
    let severity = input.structure_severity();
    let is_h3 = input.effective.policy.format == VideoPromptFormat::MinimaxH3;
    let foreign_tag = input.prompt.find("<d>").filter(|_| !is_h3);
    let malformed_tag = malformed_dialogue_tag(input.prompt).filter(|_| is_h3);
    if let Some(start) = foreign_tag {
        findings.push(
            PromptPolicyFinding::new(
                MARKUP,
                severity,
                "Gemini Omni has no <d> dialogue tag. Write the spoken line in quotation marks.",
                "dialogue in quotation marks",
            )
            .at(input.prompt, start..start + "<d>".len()),
        );
    } else if let Some(range) = malformed_tag {
        findings.push(
            PromptPolicyFinding::new(
                MARKUP,
                severity,
                "The dialogue tag is misspelled, so the model does not read the line as speech. Write exactly <d> before the line and </d> after it.",
                "paired <d>...</d> tags",
            )
            .at(input.prompt, range),
        );
    } else if let Some(range) = unpaired_mark(&without_references(input.prompt)) {
        let mark = input.prompt.get(range.clone()).unwrap_or_default();
        findings.push(
            PromptPolicyFinding::new(
                MARKUP,
                severity,
                format!("The mark {mark} has no partner on its line, so the model cannot tell where the dialogue or on-screen text ends. Close it or remove it."),
                "paired <d>...</d> tags and quotation marks",
            )
            .at(input.prompt, range),
        );
    }
    if let Some(range) = quoted_speech(input).filter(|_| is_h3) {
        findings.push(
            PromptPolicyFinding::new(
                MARKUP,
                severity,
                "A spoken line is in quotation marks, which MiniMax H3 reads as visible text. Write it as <d>[Language] line</d>.",
                "spoken lines in <d>...</d>",
            )
            .at(input.prompt, range),
        );
    }
    for reference in input.reference_texts {
        let Some(range) = unpaired_mark(reference.text()) else {
            continue;
        };
        let mark = reference.text().get(range).unwrap_or_default();
        findings.push(
            PromptPolicyFinding::new(
                MARKUP,
                severity,
                format!(
                    "The text of asset `{}` has the unpaired mark {mark}, which breaks the quoting of the compiled prompt. Fix the asset text, or use @{{id#image}} with an English phrase.",
                    reference.address()
                ),
                "paired <d>...</d> tags and quotation marks",
            )
            .from_reference(reference, mark),
        );
    }
    findings
}

fn author_language_finding(input: &PromptPolicyInput<'_>) -> Option<PromptPolicyFinding> {
    let range = first_cjk_run(&unquoted_prose(input.prompt))?;
    let text = input.prompt.get(range.clone()).unwrap_or_default();
    Some(
        PromptPolicyFinding::new(
            LANGUAGE,
            input.language_severity(),
            format!(
                "This model needs an English prompt body, but \"{text}\" is outside dialogue and quoted on-screen text. {}",
                input.language_advice()
            ),
            ENGLISH_BODY,
        )
        .at(input.prompt, range),
    )
}

fn reference_language_findings(input: &PromptPolicyInput<'_>) -> Vec<PromptPolicyFinding> {
    let policy = input.effective.policy;
    let expects_english = policy.language == PromptLanguage::English
        || (input.effective.declared
            && policy.reference_expansion == ReferenceExpansion::EnglishAnchor);
    if !expects_english {
        return Vec::new();
    }
    let prose = quoted_blanked(input.prompt);
    input
        .reference_texts
        .iter()
        .filter(|reference| !is_blank(&prose, reference.prompt_range().clone()))
        .filter_map(|reference| {
            let text = unquoted_prose(reference.text());
            let foreign = text.get(first_cjk_run(&text)?)?;
            if reference.chosen_text() {
                let is_reported =
                    policy.language == PromptLanguage::English && !input.translates_before_send;
                return is_reported.then(|| {
                    PromptPolicyFinding::new(
                        LANGUAGE,
                        input.language_severity(),
                        format!(
                            "This model needs an English prompt body, but the reference to `{}` writes \"{foreign}\" into it. An English prompt uses @{{entity#image}} with an English phrase, or @{{entity#anchor}} when the entity has an English anchor. {}",
                            reference.address(),
                            input.language_advice()
                        ),
                        ENGLISH_BODY,
                    )
                    .from_reference(reference, foreign)
                });
            }
            let phrase = if input.translates_before_send {
                "an anchor phrase"
            } else {
                "an English anchor phrase"
            };
            Some(
                PromptPolicyFinding::new(
                    ASSET_LANGUAGE,
                    input.structure_severity(),
                    format!(
                        "This model needs an English prompt body, but the reference to `{}` expands to \"{foreign}\" in the compiled prompt, because the asset has no English anchor. Replace it with @{{entity#image}} plus {phrase}, or add <anchor lang=\"en\"> to the asset.",
                        reference.address()
                    ),
                    format!(
                        "<anchor lang=\"en\"> on the selected variant, or @{{entity#image}} with {phrase}"
                    ),
                )
                .from_reference(reference, foreign),
            )
        })
        .collect()
}

fn length_finding(input: &PromptPolicyInput<'_>) -> Option<PromptPolicyFinding> {
    let maximum = input.maximum_characters?;
    let count = input.rendered?.chars().count();
    (count > maximum).then(|| {
        let mut finding = PromptPolicyFinding::new(
            TOO_LONG,
            Severity::Error,
            format!(
                "The compiled prompt has {count} characters; this model accepts at most {maximum}. Cut repeated appearance, background and light first."
            ),
            maximum.to_string(),
        );
        finding.value = Some(count.to_string());
        finding
    })
}

fn blank_range(text: &mut String, range: Range<usize>) {
    let blanks = " ".repeat(range.len());
    text.replace_range(range, &blanks);
}

fn without_references(text: &str) -> String {
    let mut prose = text.to_owned();
    let range = 0..text.len();
    for reference in scan_references(text, std::slice::from_ref(&range)) {
        blank_range(&mut prose, reference.span());
    }
    prose
}

pub(crate) fn unquoted_prose(text: &str) -> String {
    let mut prose = without_references(text);
    blank_quotations(&mut prose);
    prose
}

fn quoted_blanked(text: &str) -> String {
    let mut prose = text.to_owned();
    blank_quotations(&mut prose);
    prose
}

fn blank_quotations(prose: &mut String) -> Vec<Range<usize>> {
    QUOTATION_MARKS
        .into_iter()
        .flat_map(|(open, close)| blank_pairs(prose, open, close))
        .collect()
}

pub(crate) fn quotation_ranges(text: &str) -> Vec<Range<usize>> {
    blank_quotations(&mut text.to_owned())
}

fn blank_pairs(prose: &mut String, open: &str, close: &str) -> Vec<Range<usize>> {
    let mut pairs = Vec::new();
    let mut cursor = 0;
    while let Some(start) = prose
        .get(cursor..)
        .and_then(|rest| rest.find(open))
        .map(|offset| cursor + offset)
    {
        let body = start + open.len();
        let Some(end) = prose
            .get(body..)
            .and_then(|rest| rest.find(close))
            .map(|offset| body + offset)
        else {
            break;
        };
        let content = prose.get(body..end).unwrap_or_default();
        let spans_lines = content.contains('\n');
        let is_unpaired = if open == close {
            spans_lines || follows_digit(prose, start)
        } else {
            content.contains(open) && (spans_lines || open.starts_with('<'))
        };
        if is_unpaired {
            cursor = body;
            continue;
        }
        cursor = end + close.len();
        blank_range(prose, start..cursor);
        pairs.push(start..cursor);
    }
    pairs
}

fn malformed_dialogue_tag(text: &str) -> Option<Range<usize>> {
    text.match_indices('<').find_map(|(start, _)| {
        let rest = text.get(start + 1..)?;
        let end = rest.find(['>', '<', '\n']).unwrap_or(rest.len());
        let is_closed = rest.get(end..)?.starts_with('>');
        let name = rest
            .get(..end)?
            .trim_matches(|character: char| character == '/' || character.is_whitespace());
        let is_dialogue = name.eq_ignore_ascii_case("d")
            || name
                .get(..2)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("d "));
        let range = start..start + 1 + end + usize::from(is_closed);
        let tag = text.get(range.clone())?;
        (is_dialogue
            && (is_closed || !rest.starts_with(char::is_whitespace))
            && !["<d>", "</d>"].contains(&tag))
        .then_some(range)
    })
}

fn quoted_speech(input: &PromptPolicyInput<'_>) -> Option<Range<usize>> {
    let prompt = input.prompt;
    let mut prose = prompt.to_owned();
    let mut tagged = Vec::new();
    let mut quoted = Vec::new();
    for (open, close) in QUOTATION_MARKS {
        for range in blank_pairs(&mut prose, open, close) {
            let body = prompt
                .get(range.start + open.len()..range.end - close.len())
                .unwrap_or_default()
                .trim();
            if open.starts_with('<') {
                tagged.push(body);
            } else {
                quoted.push((range.start..range.start + open.len(), body));
            }
        }
    }
    quoted
        .into_iter()
        .filter(|(mark, body)| {
            let is_known_line = input.spoken_lines.iter().any(|line| line == body)
                && !tagged.iter().any(|line| line.contains(body));
            is_known_line
                || starts_with_dialogue_language(body)
                || prompt
                    .get(..mark.start)
                    .is_some_and(ends_with_speaker_introduction)
        })
        .map(|(mark, _)| mark)
        .min_by_key(|mark| mark.start)
}

fn starts_with_dialogue_language(body: &str) -> bool {
    body.strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .is_some_and(|(language, _)| DIALOGUE_LANGUAGES.contains(&language))
}

fn ends_with_speaker_introduction(before: &str) -> bool {
    let line = before.rsplit('\n').next().unwrap_or_default();
    let Some((_, speaker)) = line.rsplit_once("(S") else {
        return false;
    };
    let Some(introduction) = without_leading_digits(speaker).map(str::trim_end) else {
        return false;
    };
    introduction.ends_with([',', ':', '，', '：'])
        && !introduction.contains("<d>")
        && SPEECH_CUES.iter().any(|cue| introduction.contains(cue))
        && !VISIBLE_TEXT_CUES
            .iter()
            .any(|cue| introduction.contains(cue))
}

pub(crate) fn follows_digit(text: &str, offset: usize) -> bool {
    text.get(..offset)
        .is_some_and(|before| before.ends_with(|character: char| character.is_ascii_digit()))
}

fn unpaired_mark(text: &str) -> Option<Range<usize>> {
    let prose = quoted_blanked(text);
    QUOTATION_MARKS
        .iter()
        .flat_map(|(open, close)| [*open, *close])
        .filter_map(|mark| {
            prose
                .match_indices(mark)
                .map(|(start, _)| start..start + mark.len())
                .find(|range| mark.starts_with('<') || !follows_digit(&prose, range.start))
        })
        .min_by_key(|range| range.start)
}

fn is_blank(prose: &str, range: Range<usize>) -> bool {
    prose
        .get(range)
        .is_some_and(|text| !text.is_empty() && text.trim().is_empty())
}

pub(crate) fn is_quoted(prompt: &str, range: Range<usize>) -> bool {
    is_blank(&quoted_blanked(prompt), range)
}

pub(crate) fn is_cjk(character: char) -> bool {
    matches!(
        character,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn first_cjk_run(prose: &str) -> Option<Range<usize>> {
    let start = prose.find(is_cjk)?;
    let length = prose
        .get(start..)?
        .chars()
        .take_while(|character| is_cjk(*character))
        .map(char::len_utf8)
        .sum::<usize>();
    Some(start..start + length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use providers::{PromptPolicy, ServerRewrite};

    const PLAIN: &str = "integrated_multimodal_description: [Shot 1] Rain.\n\noverall_soundscape: Rain.\n\nnon_diegetic_music: N/A";

    fn declared(format: VideoPromptFormat) -> EffectivePromptPolicy {
        let mut effective = EffectivePromptPolicy::default();
        effective.declared = true;
        effective.policy = PromptPolicy::new(
            format,
            PromptLanguage::English,
            ReferenceExpansion::EnglishAnchor,
            ServerRewrite::None,
        );
        effective
    }

    fn input<'a>(
        effective: EffectivePromptPolicy,
        origin: PromptOrigin,
        prompt: &'a str,
    ) -> PromptPolicyInput<'a> {
        PromptPolicyInput {
            effective,
            origin,
            keeps_language: false,
            translates_before_send: false,
            prompt,
            first_frame: false,
            last_frame: false,
            has_references: false,
            duration_seconds: None,
            spoken_lines: &[],
            reference_texts: &[],
            rendered: Some(prompt),
            maximum_characters: None,
        }
    }

    fn found(input: &PromptPolicyInput<'_>) -> Vec<(DiagnosticCode, Severity)> {
        check_prompt_policy(input)
            .into_iter()
            .map(|finding| (finding.code, finding.severity))
            .collect()
    }

    #[test]
    fn severity_follows_the_origin_and_whether_the_policy_is_declared() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let mut undeclared = h3;
        undeclared.declared = false;
        let prompt = "雨夜。";
        for (effective, origin, structure, language) in [
            (h3, PromptOrigin::Proposal, Severity::Error, Severity::Error),
            (h3, PromptOrigin::CheckedDraft, Severity::Error, Severity::Error),
            (h3, PromptOrigin::Legacy, Severity::Warning, Severity::Warning),
            (undeclared, PromptOrigin::Proposal, Severity::Warning, Severity::Error),
            (undeclared, PromptOrigin::CheckedDraft, Severity::Warning, Severity::Warning),
            (undeclared, PromptOrigin::Legacy, Severity::Warning, Severity::Warning),
        ] {
            assert_eq!(
                found(&input(effective, origin, prompt)),
                [(KEY_ORDER, structure), (LANGUAGE, language)],
                "{origin:?}"
            );
        }
    }

    #[test]
    fn the_language_choice_downgrades_author_text_but_never_an_asset_fallback() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let prompt = PLAIN.replace("[Shot 1] Rain.", "[Shot 1] @{linxiao} 走来。");
        let start = prompt.find("@{linxiao}").expect("reference");
        let texts = [PromptReferenceText::new(
            "linxiao",
            start..start + "@{linxiao}".len(),
            "黑发微乱。",
            false,
        )];
        let mut kept = input(h3, PromptOrigin::CheckedDraft, &prompt);
        kept.keeps_language = true;
        kept.reference_texts = &texts;
        assert_eq!(
            found(&kept),
            [(LANGUAGE, Severity::Warning), (ASSET_LANGUAGE, Severity::Error)]
        );
        let chosen = [PromptReferenceText::new(
            "linxiao",
            start..start + "@{linxiao}".len(),
            "黑发微乱。",
            true,
        )];
        kept.reference_texts = &chosen;
        assert_eq!(
            found(&kept),
            [(LANGUAGE, Severity::Warning), (LANGUAGE, Severity::Warning)]
        );
    }

    #[test]
    fn language_messages_never_ask_for_a_translation_the_user_did_not_choose() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let prompt = PLAIN.replace("[Shot 1] Rain.", "[Shot 1] @{linxiao} 走来。");
        let start = prompt.find("@{linxiao}").expect("reference");
        let range = start..start + "@{linxiao}".len();
        let chosen = [PromptReferenceText::new("linxiao", range.clone(), "黑发微乱。", true)];
        let mut checked = input(h3, PromptOrigin::Proposal, &prompt);
        checked.reference_texts = &chosen;
        for (keeps_language, advice) in
            [(false, SENT_LANGUAGE_ADVICE), (true, KEPT_LANGUAGE_ADVICE)]
        {
            checked.keeps_language = keeps_language;
            let findings = check_prompt_policy(&checked);
            assert_eq!(findings.len(), 2);
            assert!(findings.iter().all(|finding| finding.message.ends_with(advice)));
        }
        checked.keeps_language = false;
        let expanded = [PromptReferenceText::new("linxiao", range, "黑发微乱。", false)];
        checked.reference_texts = &expanded;
        for (translates_before_send, asks_for_english) in [(false, true), (true, false)] {
            checked.translates_before_send = translates_before_send;
            let findings = check_prompt_policy(&checked);
            let asset = findings
                .iter()
                .find(|finding| finding.code == ASSET_LANGUAGE)
                .expect("asset finding");
            for text in [&asset.message, &asset.expected] {
                assert_eq!(text.contains("an English anchor phrase"), asks_for_english);
            }
        }
    }

    #[test]
    fn translation_defers_prose_language_and_length_but_keeps_structure_and_asset_checks() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let prompt = PLAIN.replace("[Shot 1] Rain.", "[Shot 1] @{linxiao} 走来。");
        let start = prompt.find("@{linxiao}").expect("reference");
        let range = start..start + "@{linxiao}".len();
        let rendered = "字".repeat(COLAB_MAXIMUM_CHARACTERS + 1);
        let chosen = [PromptReferenceText::new("linxiao", range.clone(), "黑发微乱。", true)];
        let mut translated = input(h3, PromptOrigin::CheckedDraft, &prompt);
        translated.translates_before_send = true;
        translated.rendered = Some(&rendered);
        translated.maximum_characters = Some(COLAB_MAXIMUM_CHARACTERS);
        translated.reference_texts = &chosen;
        assert_eq!(found(&translated), Vec::new());
        let expanded = [PromptReferenceText::new("linxiao", range, "黑发微乱。", false)];
        translated.reference_texts = &expanded;
        translated.first_frame = true;
        assert_eq!(
            found(&translated),
            [(FRAME_LINE, Severity::Error), (ASSET_LANGUAGE, Severity::Error)]
        );
        translated.first_frame = false;
        translated.prompt = "雨夜。";
        translated.reference_texts = &[];
        assert_eq!(found(&translated), [(KEY_ORDER, Severity::Error)]);
    }

    #[test]
    fn quoted_references_are_exempt_by_their_own_position_when_others_do_not_resolve() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        for (shot, resolved, expected) in [
            (
                "A sign reads \"@{missing#name}\" beside @{linxiao}.",
                "@{linxiao}",
                vec![(ASSET_LANGUAGE, Severity::Error)],
            ),
            (
                "@{missing} says, <d>[Chinese] @{linxiao#name}</d>",
                "@{linxiao#name}",
                Vec::new(),
            ),
            (
                "@{missing} walks past a sign reading “@{linxiao#name}”.",
                "@{linxiao#name}",
                Vec::new(),
            ),
        ] {
            let prompt = PLAIN.replace("[Shot 1] Rain.", &format!("[Shot 1] {shot}"));
            let start = prompt.find(resolved).expect("reference");
            let texts = [PromptReferenceText::new(
                "linxiao",
                start..start + resolved.len(),
                "林霄",
                resolved.contains('#'),
            )];
            let mut checked = input(h3, PromptOrigin::CheckedDraft, &prompt);
            checked.reference_texts = &texts;
            assert_eq!(found(&checked), expected, "{shot}");
        }
    }

    #[test]
    fn unpaired_marks_are_reported_apart_for_the_prompt_and_its_assets() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let open = PLAIN.replace("[Shot 1] Rain.", "[Shot 1] She says, <d>[Chinese] Go.");
        assert_eq!(
            found(&input(h3, PromptOrigin::CheckedDraft, &open)),
            [(MARKUP, Severity::Error)]
        );
        let prompt = PLAIN.replace("[Shot 1] Rain.", "[Shot 1] @{sign} glows.");
        let start = prompt.find("@{sign}").expect("reference");
        let texts = [PromptReferenceText::new(
            "sign",
            start..start + "@{sign}".len(),
            "a sign reading “Exit",
            false,
        )];
        let mut with_asset = input(h3, PromptOrigin::CheckedDraft, &prompt);
        with_asset.reference_texts = &texts;
        let findings = check_prompt_policy(&with_asset);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, MARKUP);
        assert_eq!(findings[0].field, "sign");
        assert_eq!(findings[0].value.as_deref(), Some("“"));
        assert_eq!(
            found(&input(h3, PromptOrigin::CheckedDraft, PLAIN)),
            Vec::new()
        );
    }

    #[test]
    fn dialogue_tags_must_be_spelled_and_closed_one_by_one() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        for (speech, value) in [
            ("<D>[English] Go.</D>", "<D>"),
            ("<d >[English] Go.</d>", "<d >"),
            ("<d>[English] Go.< /d>", "< /d>"),
            ("<d>[English] Go. He says, <d>[English] No.</d>", "<d>"),
            ("a sign reading “Exit\nand “Open”", "“"),
        ] {
            let prompt = PLAIN.replace("Rain.\n\noverall", &format!("{speech}\n\noverall"));
            let findings = check_prompt_policy(&input(h3, PromptOrigin::CheckedDraft, &prompt));
            assert_eq!(findings.len(), 1, "{speech}: {findings:?}");
            assert_eq!(findings[0].code, MARKUP, "{speech}");
            assert_eq!(findings[0].value.as_deref(), Some(value), "{speech}");
        }
    }

    #[test]
    fn known_h3_speech_in_quotation_marks_is_reported_but_signs_are_not() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let lines = ["末班车走了。".to_owned()];
        for (shot, is_reported) in [
            ("The woman (S1) says in a low, tired voice, \"Go home.\"", true),
            ("The two children (S1) (S2) says: “Go home.”", true),
            ("She answers “[Chinese] 走吧。”", true),
            ("She answers “末班车走了。”", true),
            ("She says, <d>[Chinese] 末班车走了。</d> under “末班车走了。”", false),
            ("The woman (S1) says nothing under a sign that reads, “Exit”", false),
            ("The woman (S1) says, <d>[English] Go.</d> A sign, “Exit”, glows", false),
            ("A sign says “出口”", false),
        ] {
            let prompt = PLAIN.replace("[Shot 1] Rain.", &format!("[Shot 1] {shot}."));
            let mut spoken = input(h3, PromptOrigin::CheckedDraft, &prompt);
            spoken.spoken_lines = &lines;
            let expected = if is_reported {
                vec![(MARKUP, Severity::Error)]
            } else {
                Vec::new()
            };
            assert_eq!(found(&spoken), expected, "{shot}");
            spoken.effective = declared(VideoPromptFormat::GeminiOmni);
            assert_eq!(
                found(&spoken).is_empty(),
                !shot.contains("<d>"),
                "{shot}"
            );
        }
    }

    #[test]
    fn chinese_visible_text_after_a_speaker_is_not_reported_as_speech() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let mut cases = vec![
            (
                "女人 (S1) 低声说完后看向霓虹灯牌，写着：“营业中”。".to_owned(),
                false,
            ),
            ("女人 (S1) 低声说：“走吧。”".to_owned(), true),
        ];
        cases.extend(
            [
                "写着", "字样", "灯牌", "招牌", "牌子", "标语", "字幕", "标题", "文字",
            ]
            .map(|cue| (format!("女人 (S1) 说完话，{cue}：“营业中”。"), false)),
        );
        for (shot, is_reported) in cases {
            let prompt = PLAIN.replace("[Shot 1] Rain.", &format!("[Shot 1] {shot}"));
            let mut translated = input(h3, PromptOrigin::CheckedDraft, &prompt);
            translated.translates_before_send = true;
            let expected = if is_reported {
                vec![(MARKUP, Severity::Error)]
            } else {
                Vec::new()
            };
            assert_eq!(found(&translated), expected, "{shot}");
        }
    }

    #[test]
    fn frame_lines_must_match_the_final_shot_and_the_known_duration() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let body = PLAIN.replace(
            "[Shot 1] Rain.",
            "[Shot 1] Rain. [Shot 2] At 00:03.500, the camera cuts to a pier.",
        );
        for (first_frame, sentence) in [(true, BOTH_FRAMES_SENTENCE), (false, LAST_FRAME_SENTENCE)]
        {
            for (shot, seconds, duration, is_valid) in [
                ("Shot 2", "6.00", Some(6.0), true),
                ("Shot 2", "9.99", None, true),
                ("Shot 1", "6.00", Some(6.0), false),
                ("Shot 2", "5.00", Some(6.0), false),
                ("Shot 2", "6.0", None, false),
            ] {
                let line = sentence.replace("Shot N", shot).replace("S.SS", seconds);
                let prompt = format!("{line}\n\n{body}");
                let mut framed = input(h3, PromptOrigin::CheckedDraft, &prompt);
                framed.first_frame = first_frame;
                framed.last_frame = true;
                framed.duration_seconds = duration;
                let findings = check_prompt_policy(&framed);
                assert_eq!(findings.is_empty(), is_valid, "{line}: {findings:?}");
                if let (Some(finding), Some(_)) = (findings.first(), duration) {
                    assert_eq!(finding.code, FRAME_LINE);
                    assert_eq!(
                        finding.expected,
                        sentence.replace("Shot N", "Shot 2").replace("S.SS", "6.00")
                    );
                }
            }
        }
        assert_eq!(known_duration(Some("6s"), Some("5")), Some(6.0));
        assert_eq!(known_duration(None, Some("5")), Some(5.0));
        assert_eq!(known_duration(Some("auto"), Some("5")), None);
        assert_eq!(known_duration(Some("-1"), None), None);
    }

    #[test]
    fn the_length_limit_belongs_to_the_provider_and_not_to_the_rewrite_policy() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let rendered = "字".repeat(COLAB_MAXIMUM_CHARACTERS + 1);
        let mut long = input(h3, PromptOrigin::Legacy, PLAIN);
        long.rendered = Some(&rendered);
        long.maximum_characters = maximum_prompt_characters("studio");
        assert_eq!(found(&long), Vec::new());
        long.maximum_characters = maximum_prompt_characters("colab");
        assert_eq!(found(&long), [(TOO_LONG, Severity::Error)]);
    }

    #[test]
    fn blank_legacy_prompts_have_nothing_to_check() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        assert_eq!(found(&input(h3, PromptOrigin::Legacy, " ")), Vec::new());
        assert_eq!(
            found(&input(h3, PromptOrigin::CheckedDraft, "")),
            [(KEY_ORDER, Severity::Error)]
        );
    }
}
