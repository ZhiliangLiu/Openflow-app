use std::ops::Range;

use project_model::{
    CompilePlan, Diagnostic, DiagnosticCode, InputRole, PromptMetadata, PromptReferenceText,
    Severity, scan_references,
};
use providers::{
    EffectivePromptPolicy, PromptLanguage, ReferenceExpansion, ServerRewrite, VideoPromptFormat,
};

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
const FRAME_SENTENCE_OPENINGS: [&str; 2] = [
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
const QUOTATION_MARKS: [(&str, &str); 5] = [
    ("<d>", "</d>"),
    ("\"", "\""),
    ("“", "”"),
    ("「", "」"),
    ("『", "』"),
];
const SELF_HOSTED_H3_MAXIMUM_CHARACTERS: usize = 4_000;
const ENGLISH_BODY: &str = "English prose, with other languages only in <d>[Chinese] ...</d> or quoted dialogue and on-screen text";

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
    pub(crate) prompt: &'a str,
    pub(crate) first_frame: bool,
    pub(crate) last_frame: bool,
    pub(crate) has_references: bool,
    pub(crate) reference_texts: &'a [PromptReferenceText],
    pub(crate) rendered: Option<&'a str>,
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
            return Severity::Warning;
        }
        match self.origin {
            PromptOrigin::Proposal => Severity::Error,
            PromptOrigin::CheckedDraft | PromptOrigin::Legacy if self.effective.declared => {
                Severity::Error
            }
            PromptOrigin::CheckedDraft | PromptOrigin::Legacy => Severity::Warning,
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
    if policy.language == PromptLanguage::English {
        findings.extend(author_language_finding(input));
    }
    findings.extend(reference_language_findings(input));
    findings.extend(length_finding(input));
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
    let mut lines = prompt.lines();
    let first_line = lines.next().unwrap_or_default();
    let followed_by_blank_line = lines.next().is_some_and(|line| line.trim().is_empty());
    if followed_by_blank_line && fills_frame_sentence(first_line.trim_end(), sentence) {
        return None;
    }
    let replacement = if sentence.contains("S.SS") {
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

fn fills_frame_sentence(line: &str, sentence: &str) -> bool {
    let Some((before, rest)) = sentence.split_once("Shot N") else {
        return line == sentence;
    };
    let Some((between, after)) = rest.split_once("S.SS") else {
        return false;
    };
    line.strip_prefix(before)
        .and_then(|line| line.strip_prefix("Shot "))
        .and_then(without_leading_digits)
        .and_then(|line| line.strip_prefix(between))
        .and_then(without_leading_digits)
        .and_then(|line| line.strip_prefix('.'))
        .and_then(|line| {
            let end = without_leading_digits(line)?;
            (line.len() - end.len() == 2).then_some(end)
        })
        .is_some_and(|line| line == after)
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
    let foreign_tag = input
        .prompt
        .find("<d>")
        .filter(|_| input.effective.policy.format == VideoPromptFormat::GeminiOmni);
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
                "This model needs an English prompt body, but \"{text}\" is outside dialogue and quoted on-screen text. Self-hosted H3 and Gemini Omni do not translate it. Write it in English."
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
    let range = 0..input.prompt.len();
    let references = scan_references(input.prompt, std::slice::from_ref(&range))
        .filter(|reference| reference.is_valid())
        .map(|reference| reference.span());
    input
        .reference_texts
        .iter()
        .zip(references)
        .filter(|(_, span)| !is_blank(&prose, span.clone()))
        .filter_map(|(reference, _)| {
            let text = unquoted_prose(reference.text());
            let foreign = text.get(first_cjk_run(&text)?)?;
            if reference.chosen_text() {
                return (policy.language == PromptLanguage::English).then(|| {
                    PromptPolicyFinding::new(
                        LANGUAGE,
                        input.language_severity(),
                        format!(
                            "This model needs an English prompt body, but the reference to `{}` writes \"{foreign}\" into it. Use @{{entity#image}} with an English phrase, or @{{entity#anchor}} when the entity has an English anchor.",
                            reference.address()
                        ),
                        ENGLISH_BODY,
                    )
                    .from_reference(reference, foreign)
                });
            }
            Some(
                PromptPolicyFinding::new(
                    ASSET_LANGUAGE,
                    input.structure_severity(),
                    format!(
                        "This model needs an English prompt body, but the reference to `{}` expands to \"{foreign}\" in the compiled prompt, because the asset has no English anchor. Replace it with @{{entity#image}} plus an English anchor phrase, or add <anchor lang=\"en\"> to the asset.",
                        reference.address()
                    ),
                    "<anchor lang=\"en\"> on the selected variant, or @{entity#image} with an English phrase",
                )
                .from_reference(reference, foreign),
            )
        })
        .collect()
}

fn length_finding(input: &PromptPolicyInput<'_>) -> Option<PromptPolicyFinding> {
    let policy = input.effective.policy;
    let is_self_hosted_h3 = input.effective.declared
        && policy.format == VideoPromptFormat::MinimaxH3
        && policy.server_rewrite == ServerRewrite::None;
    let count = input.rendered?.chars().count();
    (is_self_hosted_h3 && count > SELF_HOSTED_H3_MAXIMUM_CHARACTERS).then(|| {
        let mut finding = PromptPolicyFinding::new(
            TOO_LONG,
            Severity::Error,
            format!(
                "The compiled prompt has {count} characters; this model accepts at most {SELF_HOSTED_H3_MAXIMUM_CHARACTERS}. Cut repeated appearance, background and light first."
            ),
            SELF_HOSTED_H3_MAXIMUM_CHARACTERS.to_string(),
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

fn blank_quotations(prose: &mut String) {
    for (open, close) in QUOTATION_MARKS {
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
            let spans_lines = prose
                .get(body..end)
                .is_some_and(|quoted| quoted.contains('\n'));
            if open == close && (spans_lines || follows_digit(prose, start)) {
                cursor = body;
                continue;
            }
            cursor = end + close.len();
            blank_range(prose, start..cursor);
        }
    }
}

fn follows_digit(text: &str, offset: usize) -> bool {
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
    use providers::PromptPolicy;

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
            prompt,
            first_frame: false,
            last_frame: false,
            has_references: false,
            reference_texts: &[],
            rendered: Some(prompt),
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
            (h3, PromptOrigin::Legacy, Severity::Warning, Severity::Error),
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
    fn the_length_limit_applies_to_the_compiled_prompt_of_self_hosted_h3() {
        let h3 = declared(VideoPromptFormat::MinimaxH3);
        let rendered = "字".repeat(SELF_HOSTED_H3_MAXIMUM_CHARACTERS + 1);
        let mut long = input(h3, PromptOrigin::Legacy, PLAIN);
        long.rendered = Some(&rendered);
        assert_eq!(found(&long), [(TOO_LONG, Severity::Error)]);
        long.effective.policy.server_rewrite = ServerRewrite::Unknown;
        assert_eq!(found(&long), Vec::new());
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
