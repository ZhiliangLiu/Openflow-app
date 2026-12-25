use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::ops::Range;
use std::slice::from_ref;

use roxmltree::{Document, Node};
use serde::Serialize;

use crate::compiler::{ResolvedTarget, field_text, resolve_in_scope};
use crate::contracts::{
    DiagnosticCode, STYLE_DEFAULT_MAX_CHARS, SemanticSnapshot, SymbolCategory, SymbolId,
    SymbolScope, Target,
};
use crate::schema::{EntityKind, transliterate};
use crate::storyboard::{
    CodeFence, ParsedStoryboardRow, ParsedStoryboardTable, StoryboardRowJoin, is_han,
    parse_duration_ms, parse_storyboard_tables, states_match,
};
use crate::syntax::{SelectorValue, scan_references};

const DEFAULT_CLIP_LIMIT_MS: u64 = 15_000;
const MAXIMUM_DIALOGUE_CHARACTERS: usize = 38;
const MAXIMUM_ACTION_CHARACTERS: usize = 80;
const MAXIMUM_SPEAKER_CHARACTERS: usize = 30;
const DISTINCTIVE_CHARACTERS: usize = 4;
const SPEECH_VERB_CHARACTERS: usize = 4;
const LATIN_NAME_CHARACTERS: usize = 5;
const LOCATION_CHARACTERS: usize = 3;

const SCENE_TIMES: [&str; 34] = [
    "日", "夜", "晨", "昏", "清晨", "早晨", "早上", "上午", "中午", "正午", "午后", "下午",
    "傍晚", "黄昏", "黎明", "拂晓", "凌晨", "深夜", "夜晚", "白天", "晚上", "day", "night",
    "dawn", "dusk", "morning", "noon", "afternoon", "evening", "midnight", "late night",
    "early morning", "sunrise", "sunset",
];
const SCENE_SIDES: [&str; 14] = [
    "内", "外", "内景", "外景", "内外", "内/外", "外/内", "interior", "exterior",
    "interior/exterior", "exterior/interior", "int.", "ext.", "int./ext.",
];
const CHARACTER_LABELS: [&str; 2] = ["人物", "characters"];
const CAST_LABELS: [&str; 2] = ["出场人物", "cast"];
const NOTE_LABELS: [&str; 19] = [
    "注", "备注", "说明", "时间", "地点", "场景", "道具", "梗概", "自检", "note", "notes",
    "time", "location", "scene", "props", "synopsis", "self-check", "http", "https",
];
const ON_SCREEN_TEXT_LABELS: [&str; 3] = ["屏幕文字", "字幕", "on-screen text"];
const SOUND_SOURCES: [&str; 12] = [
    "画外音", "旁白", "内心独白", "朗读文字", "系统音", "广播", "voice-over", "narration",
    "narrator", "inner voice", "read-aloud text", "system voice",
];
const SCRIPT_TAGS: [&str; 33] = [
    "bgm", "sfx", "大特写", "特写", "近景", "中景", "全景", "远景", "镜头", "运镜", "音效",
    "配乐", "音乐", "转场", "淡入", "淡出", "叠化", "特效", "close-up", "close up",
    "extreme close", "medium shot", "wide shot", "long shot", "full shot", "camera",
    "sound effect", "music", "transition", "fade", "cut to", "effect", "chibi",
];
const CONTRASTING_CHARACTERS: &str =
    "一二三四五六七八九十零东南西北中上下左右前后内外里大小男女甲乙丙丁";
const TARGET_DURATION_LABELS: [&str; 8] = [
    "目标时长", "目标总时长", "总时长目标", "target", "target duration", "target length",
    "target runtime", "target total duration",
];
const CROSS_CLIP_PHRASES: [&str; 28] = [
    "承接上一镜", "接上一镜", "上一镜", "上一个镜头", "上个镜头", "前一镜", "前一个镜头",
    "上一片段", "上一个片段", "同上", "如上所述", "如前所述", "和刚才一样", "与刚才一样",
    "跟刚才一样", "same as above", "same as before", "same as the previous",
    "continue from previous", "continue from the previous", "continues from previous",
    "continues from the previous", "continuing from the previous", "from the previous clip",
    "from the previous shot", "previous clip", "as previously stated", "as mentioned above",
];
const TRIGGER_WORDS: [(&str, &str); 28] = [
    ("softly", "lightly, or another concrete word"),
    ("gently", "lightly, or another concrete word"),
    ("gentle", "low, light, small or faint"),
    ("cinematic glow", "a named light source and its direction"),
    ("glow", "rim light, highlight points or sharp edges"),
    ("glowing", "rim light, highlight points or sharp edges"),
    ("halo", "rim light, highlight points or sharp edges"),
    ("starburst", "highlight points"),
    ("light streaks", "highlight points"),
    ("god ray", "hard side light through floating dust"),
    ("god rays", "hard side light through floating dust"),
    ("light beam", "hard side light through floating dust"),
    ("light beams", "hard side light through floating dust"),
    ("light shafts", "hard side light through floating dust"),
    ("tyndall effect", "hard side light through floating dust"),
    ("volumetric", "hard side light through floating dust"),
    ("glistening tears", "the position and amount of tears"),
    ("ethereal", "the visible light, material and motion"),
    ("dreamy", "the visible light, material and motion"),
    ("dreamlike", "the visible light, material and motion"),
    ("丁达尔", "硬质侧光穿过浮尘"),
    ("上帝之光", "硬质侧光穿过浮尘"),
    ("体积光", "硬质侧光穿过浮尘"),
    ("光晕", "轮廓光、高光点或清晰边缘"),
    ("星芒", "高光点"),
    ("梦幻", "看得见的光线、材质和动作"),
    ("空灵", "看得见的光线、材质和动作"),
    ("唯美", "看得见的光线、材质和动作"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CreativeLintSeverity {
    #[default]
    Warning,
    Error,
}

impl CreativeLintSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CreativeLintCategory {
    #[default]
    Script,
    Storyboard,
    Prompt,
    Entity,
}

impl CreativeLintCategory {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "script" => Some(Self::Script),
            "storyboard" => Some(Self::Storyboard),
            "prompt" => Some(Self::Prompt),
            "entity" => Some(Self::Entity),
            _ => None,
        }
    }

    pub fn of_document(markdown: &str) -> Option<Self> {
        let mut lines = markdown
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim_end);
        if lines.next()? != "---" {
            return None;
        }
        let kind = lines
            .take_while(|line| *line != "---")
            .find_map(|line| line.strip_prefix("kind:"))?;
        Self::parse(kind.trim().trim_matches(['"', '\'']))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Storyboard => "storyboard",
            Self::Prompt => "prompt",
            Self::Entity => "entity",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct CreativeLintFinding {
    pub code: String,
    pub severity: CreativeLintSeverity,
    pub line: usize,
    pub message: String,
    pub subject: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct CreativeLintReport {
    pub category: CreativeLintCategory,
    pub findings: Vec<CreativeLintFinding>,
    pub unchecked: Vec<String>,
}

impl CreativeLintReport {
    fn new(category: CreativeLintCategory) -> Self {
        Self {
            category,
            ..Self::default()
        }
    }

    fn error(&mut self, code: &str, line: usize, subject: &str, message: String) {
        self.push(CreativeLintSeverity::Error, code, line, subject, message);
    }

    fn warning(&mut self, code: &str, line: usize, subject: &str, message: String) {
        self.push(CreativeLintSeverity::Warning, code, line, subject, message);
    }

    fn push(
        &mut self,
        severity: CreativeLintSeverity,
        code: &str,
        line: usize,
        subject: &str,
        message: String,
    ) {
        self.findings.push(CreativeLintFinding {
            code: code.to_owned(),
            severity,
            line,
            message,
            subject: (!subject.is_empty()).then(|| subject.to_owned()),
        });
    }

    fn in_line_order(mut self) -> Self {
        self.findings.sort_by_key(|finding| finding.line);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StoryboardLintOptions {
    pub target_duration_ms: Option<u64>,
    pub clip_limit_ms: u64,
}

impl Default for StoryboardLintOptions {
    fn default() -> Self {
        Self {
            target_duration_ms: None,
            clip_limit_ms: DEFAULT_CLIP_LIMIT_MS,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PromptLintOptions {
    pub max_chars: Option<usize>,
}

fn content_lines(markdown: &str) -> Vec<(usize, &str)> {
    let mut fence = CodeFence::default();
    let mut in_front_matter = false;
    let mut content = Vec::new();
    let lines = markdown.trim_start_matches('\u{feff}').lines();
    for (number, line) in (1usize..).zip(lines.map(str::trim)) {
        if line == "---" && (number == 1 || in_front_matter) {
            in_front_matter = number == 1;
        } else if !in_front_matter && !fence.hides(line) {
            content.push((number, line));
        }
    }
    content
}

fn split_anchor(text: &str) -> (&str, Option<&str>) {
    let text = text.trim();
    match text
        .strip_suffix('}')
        .and_then(|rest| rest.rsplit_once("{#"))
    {
        Some((title, anchor)) => (title.trim(), Some(anchor)),
        None => (text, None),
    }
}

fn heading(line: &str) -> Option<(&str, Option<&str>)> {
    let title = line.strip_prefix('#')?.trim_start_matches('#');
    title
        .starts_with(char::is_whitespace)
        .then(|| split_anchor(title))
}

fn leading_number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    Some((digits.parse().ok()?, rest))
}

fn scene_number(title: &str) -> Option<((u32, u32), &str)> {
    let (episode, rest) = leading_number(title)?;
    let (number, rest) = leading_number(rest.strip_prefix(['-', '－', '–'])?)?;
    rest.chars()
        .next()
        .is_none_or(|character| character.is_whitespace() || character.is_alphabetic())
        .then_some(((episode, number), rest.trim()))
}

fn scene_location(header: &str) -> Option<&str> {
    let (time, place) = header.split_once(['·', '・'])?;
    let time = time.trim().to_lowercase();
    let (side, location) = place.trim_start().split_once(char::is_whitespace)?;
    let side = side.to_lowercase();
    let location = location.trim();
    (SCENE_TIMES.contains(&time.as_str())
        && SCENE_SIDES.contains(&side.as_str())
        && !location.is_empty())
    .then_some(location)
}

fn is_label(label: &str, labels: &[&str]) -> bool {
    labels.iter().any(|known| known.eq_ignore_ascii_case(label))
}

fn strip_parentheses(text: &str) -> String {
    let mut depth = 0usize;
    let mut kept = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '(' | '（' => depth += 1,
            ')' | '）' => depth = depth.saturating_sub(1),
            _ if depth == 0 => kept.push(character),
            _ => {}
        }
    }
    kept
}

fn split_names(text: &str) -> Vec<String> {
    strip_parentheses(text)
        .split(['、', ',', '，', ';', '；', '/', '／'])
        .map(|name| name.trim().trim_end_matches('。').to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ScriptContent {
    Characters(Vec<String>),
    Cast(Vec<String>),
    Action,
    Dialogue { speakers: Vec<String>, text: String },
    Other,
}

impl ScriptContent {
    fn parse(line: &str) -> Self {
        if line.starts_with('△') {
            return Self::Action;
        }
        if line.starts_with(['#', '|', '>', '-', '<', '[', '【', '{', '!']) {
            return Self::Other;
        }
        let Some((label, value)) = line.split_once(['：', ':']) else {
            return Self::Other;
        };
        let speaker = strip_parentheses(label);
        let speaker = speaker.trim();
        if is_label(speaker, &CHARACTER_LABELS) {
            return Self::Characters(split_names(value));
        }
        if is_label(speaker, &CAST_LABELS) {
            return Self::Cast(split_names(value));
        }
        if speaker.is_empty()
            || speaker.chars().count() > MAXIMUM_SPEAKER_CHARACTERS
            || speaker.contains(['。', '！', '？', '!', '?', '“', '"'])
            || is_label(speaker, &NOTE_LABELS)
        {
            return Self::Other;
        }
        Self::Dialogue {
            speakers: split_names(speaker),
            text: value.trim().to_owned(),
        }
    }

    fn listed_names(&self) -> &[String] {
        match self {
            Self::Characters(names) | Self::Cast(names) => names,
            Self::Action | Self::Dialogue { .. } | Self::Other => &[],
        }
    }

    fn character_names(&self) -> &[String] {
        match self {
            Self::Characters(names) | Self::Cast(names) => names,
            Self::Dialogue { speakers, .. } => speakers,
            Self::Action | Self::Other => &[],
        }
    }

    fn spoken_text(&self) -> Option<&str> {
        match self {
            Self::Dialogue { speakers, text }
                if !speakers
                    .iter()
                    .any(|speaker| is_label(speaker, &ON_SCREEN_TEXT_LABELS)) =>
            {
                Some(text)
            }
            Self::Dialogue { .. }
            | Self::Characters(_)
            | Self::Cast(_)
            | Self::Action
            | Self::Other => None,
        }
    }
}

#[derive(Clone, Debug)]
struct ScriptLine {
    number: usize,
    text: String,
    content: ScriptContent,
}

#[derive(Clone, Debug)]
struct ScriptScene {
    line: usize,
    number: (u32, u32),
    header: String,
    location: Option<String>,
    anchor: Option<String>,
    body: Vec<ScriptLine>,
}

impl ScriptScene {
    fn character_names(&self) -> Vec<(usize, &str)> {
        self.body
            .iter()
            .flat_map(|line| {
                line.content
                    .character_names()
                    .iter()
                    .map(|name| (line.number, name.as_str()))
            })
            .filter(|(_, name)| {
                !is_label(name, &SOUND_SOURCES) && !is_label(name, &ON_SCREEN_TEXT_LABELS)
            })
            .collect()
    }
}

fn parse_script(markdown: &str) -> Vec<ScriptScene> {
    let mut scenes: Vec<ScriptScene> = Vec::new();
    let mut section: Option<String> = None;
    for (number, line) in content_lines(markdown) {
        if line.starts_with("<!-- end of script") {
            break;
        }
        if line.is_empty() || line.starts_with("<!--") {
            continue;
        }
        let text = line.replace("**", "");
        let heading = heading(&text);
        let (title, anchor) = heading.unwrap_or_else(|| split_anchor(&text));
        if heading.is_some() && anchor.is_some() {
            section = anchor.map(str::to_owned);
        }
        if let Some((scene, header)) = scene_number(title) {
            scenes.push(ScriptScene {
                line: number,
                number: scene,
                header: title.to_owned(),
                location: scene_location(header).map(str::to_owned),
                anchor: anchor.map(str::to_owned).or_else(|| section.clone()),
                body: Vec::new(),
            });
        } else if let Some(scene) = scenes.last_mut() {
            scene.body.push(ScriptLine {
                number,
                content: ScriptContent::parse(&text),
                text,
            });
        }
    }
    scenes
}

pub fn lint_script(markdown: &str, peer_scripts: &[&str]) -> CreativeLintReport {
    let mut report = CreativeLintReport::new(CreativeLintCategory::Script);
    let scenes = parse_script(markdown);
    let peers = peer_scripts
        .iter()
        .flat_map(|script| parse_script(script))
        .collect::<Vec<_>>();
    if scenes.is_empty() {
        report.error(
            "script.scene_missing",
            1,
            "",
            "No scene header was found; write `1-1 日·内 地点` (`1-1 Day · Interior Location`)"
                .to_owned(),
        );
    }
    check_scene_numbers(&scenes, &peers, &mut report);
    for scene in &scenes {
        check_scene(scene, &mut report);
    }
    check_similar_names(&scenes, &peers, &mut report);
    report.in_line_order()
}

fn check_scene_numbers(
    scenes: &[ScriptScene],
    peers: &[ScriptScene],
    report: &mut CreativeLintReport,
) {
    let mut previous: Option<(u32, u32)> = None;
    for scene in scenes {
        let (episode, number) = scene.number;
        let expected = match previous {
            Some((current, last)) if current == episode => last.saturating_add(1),
            None if peers
                .iter()
                .any(|peer| peer.number.0 == episode && peer.number.1 < number) =>
            {
                number
            }
            Some(_) | None => 1,
        };
        if number != expected {
            let place = previous.map_or_else(
                || "opens the script".to_owned(),
                |(episode, number)| format!("follows {episode}-{number}"),
            );
            report.error(
                "script.scene_sequence",
                scene.line,
                &format!("{episode}-{number}"),
                format!("Scene {episode}-{number} {place}; expected {episode}-{expected}"),
            );
        }
        previous = Some(scene.number);
    }
}

fn check_scene(scene: &ScriptScene, report: &mut CreativeLintReport) {
    if scene.location.is_none() {
        report.error(
            "script.scene_header",
            scene.line,
            &scene.header,
            format!(
                "Scene header `{}` is not `scene number, time · interior/exterior, location`",
                scene.header
            ),
        );
    }
    let characters = scene.body.iter().find_map(|line| match &line.content {
        ScriptContent::Characters(names) => Some((line.number, names)),
        ScriptContent::Cast(_)
        | ScriptContent::Action
        | ScriptContent::Dialogue { .. }
        | ScriptContent::Other => None,
    });
    for line in &scene.body {
        if let (ScriptContent::Cast(cast), Some((characters_line, characters))) =
            (&line.content, characters)
        {
            check_cast(line.number, cast, characters_line, characters, report);
        }
        if let Some(text) = line.content.spoken_text() {
            let length = character_count(text);
            if length > MAXIMUM_DIALOGUE_CHARACTERS {
                report.warning(
                    "script.dialogue_length",
                    line.number,
                    text,
                    format!(
                        "Dialogue line has {length} characters; the limit is {MAXIMUM_DIALOGUE_CHARACTERS}"
                    ),
                );
            }
        }
        if line.content == ScriptContent::Action {
            let length = character_count(&line.text);
            if length > MAXIMUM_ACTION_CHARACTERS {
                report.warning(
                    "script.action_length",
                    line.number,
                    &line.text,
                    format!(
                        "Action line has {length} characters; the limit is {MAXIMUM_ACTION_CHARACTERS}"
                    ),
                );
            }
        }
        for tag in script_tags(&line.text) {
            report.error(
                "script.forbidden_tag",
                line.number,
                tag,
                format!("`{tag}` is a camera or post-production tag; remove it from the script body"),
            );
        }
    }
}

fn check_cast(
    line: usize,
    cast: &[String],
    characters_line: usize,
    characters: &[String],
    report: &mut CreativeLintReport,
) {
    let absent = |names: &[String], others: &[String]| {
        names
            .iter()
            .filter(|name| {
                !others
                    .iter()
                    .any(|other| other.to_lowercase() == name.to_lowercase())
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    let extra = absent(cast, characters);
    let missing = absent(characters, cast);
    if extra.is_empty() && missing.is_empty() {
        return;
    }
    let mut differences = Vec::new();
    if !extra.is_empty() {
        differences.push(format!("lists {}", extra.join("、")));
    }
    if !missing.is_empty() {
        differences.push(format!("leaves out {}", missing.join("、")));
    }
    report.error(
        "script.cast_mismatch",
        line,
        &[extra, missing].concat().join("、"),
        format!(
            "The scene-end cast {}, unlike the characters on line {characters_line}",
            differences.join(" and ")
        ),
    );
}

fn character_count(text: &str) -> usize {
    let mut count = 0;
    let mut in_word = false;
    for character in text.chars() {
        if is_han(character) || matches!(character, '\u{3040}'..='\u{30ff}') {
            count += 1;
            in_word = false;
        } else if character.is_alphanumeric() {
            count += usize::from(!in_word);
            in_word = true;
        } else if !matches!(character, '\'' | '’') {
            in_word = false;
        }
    }
    count
}

fn script_tags(text: &str) -> Vec<&str> {
    text.match_indices(['[', '【'])
        .filter_map(|(start, open)| {
            let close = if open == "[" { ']' } else { '】' };
            let tail = text.get(start..)?;
            let end = tail.find(close)?;
            let label = tail.get(open.len()..end)?.trim().to_lowercase();
            let after = tail.get(end + close.len_utf8()..)?;
            (!after.starts_with('(') && SCRIPT_TAGS.iter().any(|tag| label.starts_with(tag)))
                .then(|| tail.get(..end + close.len_utf8()))
                .flatten()
        })
        .collect()
}

fn check_similar_names(
    scenes: &[ScriptScene],
    peers: &[ScriptScene],
    report: &mut CreativeLintReport,
) {
    let all = peers.iter().chain(scenes).collect::<Vec<_>>();
    let locations = all
        .iter()
        .map(|scene| {
            scene
                .location
                .iter()
                .map(|location| (scene.line, location.as_str()))
                .collect()
        })
        .collect::<Vec<Vec<_>>>();
    for (line, name, known) in variant_names(&locations, peers.len(), similar_locations) {
        report.warning(
            "script.similar_location",
            line,
            name,
            format!(
                "Location `{name}` differs by one character from `{known}`; use one name, or a clearly different one for another place"
            ),
        );
    }
    let characters = all
        .iter()
        .map(|scene| scene.character_names())
        .collect::<Vec<_>>();
    let listed_together = |left: &str, right: &str| {
        all.iter().flat_map(|scene| &scene.body).any(|line| {
            let names = line.content.listed_names();
            names.iter().any(|name| name == left) && names.iter().any(|name| name == right)
        })
    };
    let similar = |left: &str, right: &str| {
        similar_characters(left, right) && !listed_together(left, right)
    };
    for (line, name, known) in variant_names(&characters, peers.len(), similar) {
        report.warning(
            "script.similar_character",
            line,
            name,
            format!(
                "Character `{name}` differs by one character from `{known}`; use one name throughout"
            ),
        );
    }
}

fn variant_names<'a>(
    scenes: &[Vec<(usize, &'a str)>],
    skipped: usize,
    similar: impl Fn(&str, &str) -> bool,
) -> Vec<(usize, &'a str, &'a str)> {
    let mut usage: Vec<(&'a str, usize)> = Vec::new();
    for names in scenes {
        let mut seen = BTreeSet::new();
        for (_, name) in names {
            if !seen.insert(*name) {
                continue;
            }
            match usage.iter_mut().find(|(known, _)| known == name) {
                Some((_, count)) => *count += 1,
                None => usage.push((*name, 1)),
            }
        }
    }
    let established = |name: &str| {
        let position = usage.iter().position(|(known, _)| *known == name)?;
        let (_, count) = usage.get(position)?;
        usage
            .iter()
            .enumerate()
            .filter(|(index, (known, known_count))| {
                (known_count > count || (known_count == count && *index < position))
                    && similar(known, name)
            })
            .max_by_key(|(index, (_, known_count))| (*known_count, Reverse(*index)))
            .map(|(_, (known, _))| *known)
    };
    let mut variants = Vec::new();
    for names in scenes.iter().skip(skipped) {
        let mut seen = BTreeSet::new();
        for (line, name) in names {
            if seen.insert(*name)
                && let Some(known) = established(name)
            {
                variants.push((*line, *name, known));
            }
        }
    }
    variants
}

struct NameDifference {
    left: char,
    right: char,
    index: usize,
    characters: Vec<char>,
}

impl NameDifference {
    fn between(left: &str, right: &str) -> Option<Self> {
        let characters = left.chars().collect::<Vec<_>>();
        if characters.len() < 2 || characters.len() != right.chars().count() {
            return None;
        }
        let mut differences = characters
            .iter()
            .copied()
            .zip(right.chars())
            .enumerate()
            .filter(|(_, (left, right))| left != right);
        let (index, (left, right)) = differences.next()?;
        if differences.next().is_some() {
            return None;
        }
        Some(Self {
            left,
            right,
            index,
            characters,
        })
    }

    fn is_between_han(&self) -> bool {
        is_han(self.left) && is_han(self.right)
    }

    fn sounds_alike(&self) -> bool {
        let sound = |character: char| transliterate(&character.to_string());
        self.is_between_han()
            && sound(self.left).is_some_and(|left| sound(self.right) == Some(left))
    }

    fn is_latin_typo(&self) -> bool {
        let is_letter_at = |index: Option<usize>| {
            index
                .and_then(|index| self.characters.get(index))
                .is_some_and(char::is_ascii_alphabetic)
        };
        self.characters.len() >= LATIN_NAME_CHARACTERS
            && self.left.is_ascii_alphabetic()
            && self.right.is_ascii_alphabetic()
            && (is_letter_at(self.index.checked_sub(1)) || is_letter_at(self.index.checked_add(1)))
    }

    fn is_place_ending(&self) -> bool {
        self.is_between_han()
            && self.characters.len() >= LOCATION_CHARACTERS
            && self.index + 1 == self.characters.len()
            && !CONTRASTING_CHARACTERS.contains(self.left)
            && !CONTRASTING_CHARACTERS.contains(self.right)
    }
}

fn similar_characters(left: &str, right: &str) -> bool {
    NameDifference::between(left, right)
        .is_some_and(|difference| difference.sounds_alike() || difference.is_latin_typo())
}

fn similar_locations(left: &str, right: &str) -> bool {
    NameDifference::between(left, right).is_some_and(|difference| {
        difference.sounds_alike() || difference.is_latin_typo() || difference.is_place_ending()
    })
}

pub fn lint_storyboard(
    markdown: &str,
    snapshot: Option<&SemanticSnapshot>,
    script_markdown: Option<&str>,
    options: &StoryboardLintOptions,
) -> CreativeLintReport {
    let mut report = CreativeLintReport::new(CreativeLintCategory::Storyboard);
    let tables = parse_storyboard_tables(markdown);
    if tables.is_empty() {
        report.error(
            "storyboard.table_missing",
            1,
            "",
            "No storyboard table was found; it needs `镜号`, `开始状态` and `结束状态` columns"
                .to_owned(),
        );
        return report;
    }
    for table in &tables {
        check_table(table, &mut report);
    }
    check_total_duration(markdown, &tables, options, &mut report);
    check_clip_durations(&tables, options.clip_limit_ms, &mut report);
    match snapshot {
        Some(snapshot) => check_storyboard_references(markdown, &tables, snapshot, &mut report),
        None => report
            .unchecked
            .push("references: no project snapshot".to_owned()),
    }
    match script_markdown {
        Some(script) => check_dialogue_coverage(markdown, &tables, script, &mut report),
        None => report
            .unchecked
            .push("dialogue coverage: no script was given".to_owned()),
    }
    report.in_line_order()
}

fn check_table(table: &ParsedStoryboardTable, report: &mut CreativeLintReport) {
    if !table.missing_columns.is_empty() {
        let columns = table.missing_columns.join("、");
        report.error(
            "storyboard.columns_missing",
            table.header_line,
            &columns,
            format!("The table has no column {columns}; a storyboard table has 11 columns"),
        );
    }
    for row in &table.rows {
        if !row.aligned {
            report.error(
                "storyboard.row_misaligned",
                row.line,
                &row.row.shot_id,
                format!(
                    "Row {} does not have as many cells as the table header",
                    row.row.shot_id
                ),
            );
        } else if row.duration_ms.is_none() && table.has_column("时长") {
            report.error(
                "storyboard.duration_invalid",
                row.line,
                &row.row.shot_id,
                format!(
                    "Row {} has no readable duration in `{}`; write seconds, such as `4s`",
                    row.row.shot_id, row.row.duration
                ),
            );
        }
    }
    if table.has_states() {
        for pair in table.rows.windows(2) {
            if let [outgoing, incoming] = pair {
                check_join(outgoing, incoming, report);
            }
        }
    }
}

fn check_join(
    outgoing: &ParsedStoryboardRow,
    incoming: &ParsedStoryboardRow,
    report: &mut CreativeLintReport,
) {
    let ending = outgoing.row.ending_state.as_str();
    let opening = incoming.row.opening_state.as_str();
    let is_written = |state: &str| state.chars().any(char::is_alphanumeric);
    if incoming.join_kind != Some(StoryboardRowJoin::Continue)
        || !outgoing.aligned
        || !incoming.aligned
        || !is_written(ending)
        || ending.starts_with('{')
        || opening.starts_with('{')
    {
        return;
    }
    let (from, to) = (&outgoing.row.shot_id, &incoming.row.shot_id);
    if !is_written(opening) {
        report.error(
            "storyboard.opening_missing",
            incoming.line,
            to,
            format!("{to} continues {from} but its opening state is empty; {from} ends: {ending}"),
        );
    } else if !states_match(ending, opening) || changes_side_of_person(ending, opening) {
        report.warning(
            "storyboard.opening_mismatch",
            incoming.line,
            to,
            format!("{to} continues {from} but opens in another state; {from} ends: {ending}"),
        );
    }
}

fn changes_side_of_person(ending: &str, opening: &str) -> bool {
    let people = |state: &str, side: &str| {
        state
            .match_indices(side)
            .filter_map(|(index, _)| {
                let mut before = state.get(..index)?.chars().rev();
                let last = before.next().filter(|character| is_han(*character))?;
                let first = before.next().filter(|character| is_han(*character))?;
                Some((first, last))
            })
            .collect::<BTreeSet<_>>()
    };
    let moved = |from: &str, to: &str| {
        people(ending, from)
            .difference(&people(ending, to))
            .any(|person| {
                people(opening, to).contains(person) && !people(opening, from).contains(person)
            })
    };
    moved("身后", "身前") || moved("身前", "身后")
}

fn seconds(milliseconds: u64) -> String {
    format!("{}s", milliseconds as f64 / 1000.0)
}

fn document_target_duration(markdown: &str) -> Option<(usize, u64)> {
    content_lines(markdown).into_iter().find_map(|(line, text)| {
        text.replace("**", "")
            .split(['；', ';', '|'])
            .find_map(|part| {
                let (label, value) = part.split_once(['：', ':'])?;
                let label = label.trim_matches(|character: char| {
                    character.is_whitespace() || matches!(character, '-' | '*' | '#' | '>')
                });
                is_label(label, &TARGET_DURATION_LABELS)
                    .then(|| parse_duration_ms(value.trim_end_matches(['。', '.', '，', ','])))
                    .flatten()
            })
            .map(|target| (line, target))
    })
}

fn check_total_duration(
    markdown: &str,
    tables: &[ParsedStoryboardTable],
    options: &StoryboardLintOptions,
    report: &mut CreativeLintReport,
) {
    let written = document_target_duration(markdown);
    let line = written.map_or(1, |(line, _)| line);
    let target = options
        .target_duration_ms
        .or(written.map(|(_, target)| target));
    let Some(target) = target.filter(|target| *target > 0) else {
        report
            .unchecked
            .push("total duration: no target duration was given".to_owned());
        return;
    };
    let durations = tables
        .iter()
        .flat_map(|table| &table.rows)
        .map(|row| row.duration_ms.filter(|_| row.aligned))
        .collect::<Option<Vec<_>>>();
    let Some(durations) = durations else {
        report
            .unchecked
            .push("total duration: some rows have no readable duration".to_owned());
        return;
    };
    let total = durations.into_iter().fold(0, u64::saturating_add);
    let difference = total.abs_diff(target);
    if difference.saturating_mul(10) > target {
        report.warning(
            "storyboard.total_duration",
            line,
            &seconds(total),
            format!(
                "The rows add up to {}; the target is {}, so the total is {}% {}",
                seconds(total),
                seconds(target),
                difference.saturating_mul(100) / target,
                if total > target { "over" } else { "under" }
            ),
        );
    }
}

fn check_clip_durations(
    tables: &[ParsedStoryboardTable],
    limit: u64,
    report: &mut CreativeLintReport,
) {
    let rows = || {
        tables
            .iter()
            .flat_map(|table| &table.rows)
            .filter(|row| row.aligned)
            .filter_map(|row| Some((row, row.duration_ms?)))
    };
    let mut clips: BTreeMap<&str, u64> = BTreeMap::new();
    for (row, duration) in rows() {
        if let Some(clip) = &row.row.clip_node_id {
            let total = clips.entry(clip.as_str()).or_default();
            *total = total.saturating_add(duration);
        }
    }
    for (row, duration) in rows() {
        let clip = row.row.clip_node_id.as_ref().map(SymbolId::as_str);
        let total = clip
            .and_then(|clip| clips.get(clip).copied())
            .unwrap_or(duration);
        if total > limit {
            let name = clip.unwrap_or(&row.row.shot_id);
            report.error(
                "storyboard.clip_over_limit",
                row.line,
                name,
                format!(
                    "Clip {name} lasts {}; the limit is {}",
                    seconds(total),
                    seconds(limit)
                ),
            );
        }
    }
}

fn check_storyboard_references(
    markdown: &str,
    tables: &[ParsedStoryboardTable],
    snapshot: &SemanticSnapshot,
    report: &mut CreativeLintReport,
) {
    let lines = markdown.lines().collect::<Vec<_>>();
    for row in tables.iter().flat_map(|table| &table.rows) {
        let Some(line) = lines.get(row.line.saturating_sub(1)) else {
            continue;
        };
        let range = 0..line.len();
        let mut seen = BTreeSet::new();
        for reference in scan_references(line, from_ref(&range)) {
            let code = match reference.error() {
                Some(error) => Some(error.code().code()),
                None => Target::parse(reference.text())
                    .and_then(|target| resolve_in_scope(snapshot, &SymbolScope::Global, &target))
                    .err()
                    .map(|diagnostic| diagnostic.code().as_str()),
            };
            if let Some(code) = code
                && seen.insert(reference.text())
            {
                report.error(
                    code,
                    row.line,
                    reference.text(),
                    format!("`{}` does not resolve in this project", reference.text()),
                );
            }
        }
    }
}

struct SpokenLine {
    scene: usize,
    number: usize,
    display: String,
    sentences: Vec<String>,
}

impl SpokenLine {
    fn text(&self) -> String {
        self.sentences.concat()
    }
}

fn normalized(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_distinctive(text: &str) -> bool {
    text.chars().count() >= DISTINCTIVE_CHARACTERS
}

fn sentences(text: &str, speakers: &BTreeSet<String>) -> Vec<String> {
    let text = strip_parentheses(text)
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n");
    let mut found = Vec::new();
    for spoken in text.split_inclusive(['：', ':']) {
        let is_label = spoken.ends_with(['：', ':']);
        let mut parts = spoken
            .split([
                '：', ':', '。', '！', '？', '!', '?', '.', '…', '；', ';', '/', '\n', '“', '”',
                '"', '「', '」', '『', '』',
            ])
            .map(normalized)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        if is_label
            && let Some(last) = parts.last_mut()
            && let Some(start) = speaker_start(last, speakers)
        {
            last.truncate(start);
        }
        found.extend(parts.into_iter().filter(|part| !part.is_empty()));
    }
    found
}

fn speaker_start(text: &str, speakers: &BTreeSet<String>) -> Option<usize> {
    speakers
        .iter()
        .filter_map(|speaker| {
            let start = text.rfind(speaker.as_str())?;
            let after = text.get(start + speaker.len()..)?;
            (after.chars().count() <= SPEECH_VERB_CHARACTERS).then_some(start)
        })
        .min()
}

fn window_count(cell: &[String], sentences: &[String]) -> usize {
    if sentences.is_empty() {
        return 0;
    }
    cell.windows(sentences.len())
        .filter(|window| *window == sentences)
        .count()
}

fn spoken_count(cell: &[String], line: &SpokenLine, lines: &[&SpokenLine]) -> usize {
    let longer = || {
        lines
            .iter()
            .filter(|other| other.sentences != line.sentences)
    };
    let nested = longer()
        .map(|other| {
            window_count(cell, &other.sentences)
                * window_count(&other.sentences, &line.sentences)
        })
        .sum::<usize>();
    let exact = window_count(cell, &line.sentences).saturating_sub(nested);
    let text = line.text();
    if exact > 0 || !is_distinctive(&text) {
        return exact;
    }
    let joined = cell.concat();
    let nested = longer()
        .map(|other| other.text())
        .filter(|other| other.contains(&text))
        .map(|other| joined.matches(other.as_str()).count())
        .sum::<usize>();
    joined
        .matches(text.as_str())
        .count()
        .saturating_sub(nested)
}

#[derive(Default)]
struct CoverageGroup {
    tables: Vec<usize>,
    scenes: Vec<usize>,
}

fn coverage_groups(
    markdown: &str,
    tables: &[ParsedStoryboardTable],
    scenes: &[ScriptScene],
) -> Vec<CoverageGroup> {
    let lines = content_lines(markdown);
    let headings = lines
        .iter()
        .filter_map(|(line, text)| Some((*line, heading(text)?)))
        .collect::<Vec<_>>();
    let matching = |title: &str, anchor: Option<&str>| {
        let positions = |is_match: &dyn Fn(&ScriptScene) -> bool| {
            scenes
                .iter()
                .enumerate()
                .filter(|(_, scene)| is_match(scene))
                .map(|(index, _)| index)
                .collect::<Vec<_>>()
        };
        match scene_number(title) {
            Some((number, _)) => positions(&|scene| scene.number == number),
            None => positions(&|scene| anchor.is_some() && scene.anchor.as_deref() == anchor),
        }
    };
    let mut groups: Vec<CoverageGroup> = Vec::new();
    let mut previous_header = 0;
    for (index, table) in tables.iter().enumerate() {
        let matched = headings
            .iter()
            .rev()
            .filter(|(line, _)| (previous_header..table.header_line).contains(line))
            .map(|(_, (title, anchor))| matching(title, *anchor))
            .find(|matched| !matched.is_empty());
        previous_header = table.header_line;
        match matched {
            Some(matched) => match groups.iter_mut().find(|group| group.scenes == matched) {
                Some(group) => group.tables.push(index),
                None => groups.push(CoverageGroup {
                    tables: vec![index],
                    scenes: matched,
                }),
            },
            None => match groups.last_mut() {
                Some(group) => group.tables.push(index),
                None => groups.push(CoverageGroup {
                    tables: vec![index],
                    scenes: Vec::new(),
                }),
            },
        }
    }
    if groups.iter().any(|group| !group.scenes.is_empty()) {
        groups.retain(|group| !group.scenes.is_empty());
        return groups;
    }
    if tables.len() == scenes.len() {
        return (0..tables.len())
            .map(|index| CoverageGroup {
                tables: vec![index],
                scenes: vec![index],
            })
            .collect();
    }
    vec![CoverageGroup {
        tables: (0..tables.len()).collect(),
        scenes: (0..scenes.len()).collect(),
    }]
}

fn check_dialogue_coverage(
    markdown: &str,
    tables: &[ParsedStoryboardTable],
    script: &str,
    report: &mut CreativeLintReport,
) {
    let scenes = parse_script(script);
    if scenes.is_empty() {
        report
            .unchecked
            .push("dialogue coverage: the script has no scene header".to_owned());
        return;
    }
    let speakers = scenes
        .iter()
        .flat_map(|scene| &scene.body)
        .flat_map(|line| line.content.character_names())
        .map(|name| normalized(name))
        .chain(SOUND_SOURCES.iter().map(|source| normalized(source)))
        .filter(|name| !name.is_empty())
        .collect::<BTreeSet<_>>();
    let mut spoken = Vec::new();
    for (scene, line) in scenes
        .iter()
        .enumerate()
        .flat_map(|(index, scene)| scene.body.iter().map(move |line| (index, line)))
    {
        let Some(text) = line.content.spoken_text() else {
            continue;
        };
        let sentences = sentences(text, &BTreeSet::new());
        if !sentences.is_empty() {
            spoken.push(SpokenLine {
                scene,
                number: line.number,
                display: line.text.clone(),
                sentences,
            });
        }
    }
    let mut seen = BTreeSet::new();
    let distinct = spoken
        .iter()
        .filter(|line| seen.insert(&line.sentences))
        .collect::<Vec<_>>();
    let groups = coverage_groups(markdown, tables, &scenes);
    for group in &groups {
        let covered = group
            .tables
            .iter()
            .filter_map(|index| tables.get(*index))
            .collect::<Vec<_>>();
        let Some(first) = covered.first() else {
            continue;
        };
        if covered.iter().any(|table| !table.has_column("台词/声音")) {
            continue;
        }
        let cells = covered
            .iter()
            .flat_map(|table| &table.rows)
            .map(|row| (row, sentences(&row.row.audio_dialogue, &speakers)))
            .collect::<Vec<_>>();
        let joined = cells
            .iter()
            .flat_map(|(_, cell)| cell.iter().map(String::as_str))
            .collect::<String>();
        for line in &distinct {
            let expected = spoken
                .iter()
                .filter(|other| {
                    group.scenes.contains(&other.scene) && other.sentences == line.sentences
                })
                .count();
            let hits = cells
                .iter()
                .flat_map(|(row, cell)| {
                    iter::repeat_n(*row, spoken_count(cell, line, &distinct))
                })
                .collect::<Vec<_>>();
            let text = line.text();
            let is_split = hits.is_empty() && is_distinctive(&text) && joined.contains(&text);
            if hits.len() < expected && !is_split {
                report.error(
                    "storyboard.dialogue_missing",
                    first.header_line,
                    &line.display,
                    format!(
                        "`{}` (script line {}) is in {} of the {expected} rows it needs",
                        line.display,
                        line.number,
                        hits.len()
                    ),
                );
            }
            if expected == 0 && !is_distinctive(&text) {
                continue;
            }
            for row in hits.iter().skip(expected) {
                report.warning(
                    "storyboard.dialogue_duplicated",
                    row.line,
                    &line.display,
                    format!(
                        "`{}` (script line {}) is spoken again in {}; the script has it {expected} time(s) in this scene",
                        line.display, line.number, row.row.shot_id
                    ),
                );
            }
        }
    }
    for (index, scene) in scenes.iter().enumerate() {
        let is_covered = groups.iter().any(|group| group.scenes.contains(&index));
        if !is_covered
            && spoken.iter().any(|line| line.scene == index)
            && let Some(table) = tables.first()
        {
            let (episode, number) = scene.number;
            report.warning(
                "storyboard.scene_uncovered",
                table.header_line,
                &scene.header,
                format!("Scene {episode}-{number} has dialogue but no storyboard table"),
            );
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptMedium {
    Text,
    Audio,
    Visual,
}

struct PromptSource {
    line: usize,
    text: String,
    medium: PromptMedium,
}

impl PromptSource {
    fn from_node(source: &str, prompt: Node<'_, '_>) -> Self {
        let start = prompt
            .first_child()
            .map_or(prompt.range().start, |child| child.range().start);
        let mut text = String::new();
        for child in prompt.children() {
            if child.is_text() {
                text.push_str(child.text().unwrap_or_default());
            } else {
                let hidden = source.get(child.range()).unwrap_or_default();
                text.push_str(&"\n".repeat(hidden.matches('\n').count()));
            }
        }
        let medium = match prompt.parent().map(|parent| parent.tag_name().name()) {
            Some("text-gen") => PromptMedium::Text,
            Some("audio-gen") => PromptMedium::Audio,
            Some(_) | None => PromptMedium::Visual,
        };
        Self {
            line: 1 + line_breaks_before(source, start),
            text,
            medium,
        }
    }

    fn line_at(&self, offset: usize) -> usize {
        self.line + line_breaks_before(&self.text, offset)
    }
}

fn line_breaks_before(text: &str, offset: usize) -> usize {
    text.get(..offset).unwrap_or_default().matches('\n').count()
}

pub fn lint_prompt(
    prompt_xml_or_text: &str,
    snapshot: Option<&SemanticSnapshot>,
    options: &PromptLintOptions,
) -> CreativeLintReport {
    lint_prompt_with_scripts(prompt_xml_or_text, snapshot, &[], options)
}

pub fn lint_prompt_with_scripts(
    prompt_xml_or_text: &str,
    snapshot: Option<&SemanticSnapshot>,
    scripts: &[&str],
    options: &PromptLintOptions,
) -> CreativeLintReport {
    let mut report = CreativeLintReport::new(CreativeLintCategory::Prompt);
    let source = prompt_xml_or_text.trim_start_matches('\u{feff}');
    let prompts = match Document::parse(source) {
        Ok(document) => document
            .descendants()
            .filter(|node| node.has_tag_name("prompt"))
            .map(|node| PromptSource::from_node(source, node))
            .collect(),
        Err(error) if source.trim_start().starts_with('<') && source.contains("<prompt") => {
            report.error(
                DiagnosticCode::INVALID_XML.as_str(),
                usize::try_from(error.pos().row).unwrap_or(1),
                "",
                format!("The node file is not valid XML: {error}"),
            );
            return report;
        }
        Err(_) => vec![PromptSource {
            line: 1,
            text: source.to_owned(),
            medium: PromptMedium::Visual,
        }],
    };
    if prompts.is_empty() {
        report.error(
            "prompt.missing",
            1,
            "",
            "The file has no `<prompt>` element".to_owned(),
        );
    }
    let names = character_names(snapshot, scripts, &mut report);
    for prompt in &prompts {
        check_prompt(prompt, snapshot, &names, options, &mut report);
    }
    report.in_line_order()
}

pub fn lint_entity(
    entity_xml: &str,
    snapshot: Option<&SemanticSnapshot>,
    scripts: &[&str],
) -> CreativeLintReport {
    let mut report = CreativeLintReport::new(CreativeLintCategory::Entity);
    let source = entity_xml.trim_start_matches('\u{feff}');
    let document = match Document::parse(source) {
        Ok(document) => document,
        Err(error) => {
            report.error(
                DiagnosticCode::INVALID_XML.as_str(),
                usize::try_from(error.pos().row).unwrap_or(1),
                "",
                format!("The entity file is not valid XML: {error}"),
            );
            return report;
        }
    };
    let root = document.root_element();
    if !root.has_tag_name("entity") {
        report.error(
            DiagnosticCode::INVALID_XML.as_str(),
            1 + line_breaks_before(source, root.range().start),
            root.tag_name().name(),
            "The file has no `<entity>` root element".to_owned(),
        );
        return report;
    }
    let names = character_names(snapshot, scripts, &mut report);
    let descriptions = root
        .children()
        .filter(|node| node.has_tag_name("variant"))
        .flat_map(|variant| {
            variant
                .children()
                .filter(|node| node.has_tag_name("desc"))
                .map(move |description| (variant.attribute("id"), description))
        })
        .map(|(variant, description)| (variant, PromptSource::from_node(source, description)))
        .collect::<Vec<_>>();
    match root.attribute("kind").and_then(EntityKind::parse) {
        Some(EntityKind::Location | EntityKind::Prop) => {
            if let Some(name) = root.attribute_node("name") {
                let name = PromptSource {
                    line: 1 + line_breaks_before(source, name.range_value().start),
                    text: name.value().to_owned(),
                    medium: PromptMedium::Visual,
                };
                check_character_names(&name, &[], &names, &mut report);
            }
            for (_, description) in &descriptions {
                let hidden = dialogue_ranges(&description.text);
                let folded = description.text.to_ascii_lowercase();
                check_cross_clip_phrases(description, &folded, &hidden, &mut report);
                check_trigger_words(description, &folded, &hidden, &mut report);
                check_character_names(description, &hidden, &names, &mut report);
            }
        }
        Some(EntityKind::Style) => {
            for (variant, description) in &descriptions {
                let length = description.text.chars().count();
                if *variant == Some(SymbolId::DEFAULT_VARIANT) && length > STYLE_DEFAULT_MAX_CHARS {
                    report.warning(
                        DiagnosticCode::STYLE_DEFAULT_LONG.as_str(),
                        description.line,
                        "",
                        format!(
                            "The `default` style description has {length} characters; the limit is {STYLE_DEFAULT_MAX_CHARS}. Keep a cue of at most 40 characters in `default` and move the detailed axes to a `bible` variant"
                        ),
                    );
                }
                let hidden = dialogue_ranges(&description.text);
                check_character_names(description, &hidden, &names, &mut report);
            }
        }
        Some(EntityKind::Character | EntityKind::Voice | EntityKind::Other) | None => {}
    }
    report.in_line_order()
}

struct CharacterName {
    text: String,
    origin: String,
}

fn character_names(
    snapshot: Option<&SemanticSnapshot>,
    scripts: &[&str],
    report: &mut CreativeLintReport,
) -> Vec<CharacterName> {
    if snapshot.is_none() {
        report
            .unchecked
            .push("character names: no project snapshot".to_owned());
    }
    let mut seen = BTreeSet::new();
    snapshot
        .map(entity_character_names)
        .unwrap_or_default()
        .into_iter()
        .chain(script_character_names(scripts))
        .filter(|name| name.text.chars().count() >= 2 && seen.insert(name.text.clone()))
        .collect()
}

fn script_character_names(scripts: &[&str]) -> Vec<CharacterName> {
    scripts
        .iter()
        .flat_map(|script| parse_script(script))
        .flat_map(|scene| {
            scene
                .character_names()
                .into_iter()
                .map(|(_, name)| CharacterName {
                    text: name.to_owned(),
                    origin: "a character in the script".to_owned(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn entity_character_names(snapshot: &SemanticSnapshot) -> Vec<CharacterName> {
    snapshot
        .global_rows()
        .filter(|row| {
            row.category() == SymbolCategory::Entity
                && row.members().is_empty()
                && row.entity_kind() == Some(EntityKind::Character)
        })
        .flat_map(|row| {
            iter::once((row.display_name(), "the name"))
                .chain(row.aliases().iter().map(|alias| (alias.as_str(), "an alias")))
                .map(|(text, role)| CharacterName {
                    text: text.to_owned(),
                    origin: format!("{role} of entity `{}`", row.root()),
                })
        })
        .collect()
}

fn dialogue_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while let Some(rest) = text.get(cursor..)
        && let Some(character) = rest.chars().next()
    {
        let start = cursor;
        cursor += character.len_utf8();
        let (open, close) = match character {
            '“' => ("“", "”"),
            '「' => ("「", "」"),
            '『' => ("『", "』"),
            '"' => ("\"", "\""),
            '<' if rest.starts_with("<d>") => ("<d>", "</d>"),
            _ => continue,
        };
        let Some(spoken) = rest.get(open.len()..) else {
            continue;
        };
        let spoken = if character == '"' {
            spoken.lines().next().unwrap_or_default()
        } else {
            spoken
        };
        if let Some(length) = spoken.find(close) {
            cursor = start + open.len() + length + close.len();
            ranges.push(start..cursor);
        }
    }
    ranges
}

fn overlaps(ranges: &[Range<usize>], range: &Range<usize>) -> bool {
    ranges
        .iter()
        .any(|other| other.start < range.end && range.start < other.end)
}

fn is_whole_phrase(text: &str, range: &Range<usize>) -> bool {
    let is_word = |character: Option<char>| {
        character.is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
    };
    let phrase = text.get(range.clone()).unwrap_or_default();
    let before = text.get(..range.start).unwrap_or_default().chars().next_back();
    let after = text.get(range.end..).unwrap_or_default().chars().next();
    !(is_word(phrase.chars().next()) && is_word(before))
        && !(is_word(phrase.chars().next_back()) && is_word(after))
        && !(phrase == "同上" && after.is_some_and(is_han))
}

fn phrase_matches(text: &str, phrases: &[&str], hidden: &[Range<usize>]) -> Vec<(usize, Range<usize>)> {
    let mut order = phrases.iter().enumerate().collect::<Vec<_>>();
    order.sort_by_key(|(_, phrase)| Reverse(phrase.len()));
    let mut taken = hidden.to_vec();
    let mut matches = Vec::new();
    for (index, phrase) in order {
        for (start, _) in text.match_indices(phrase) {
            let range = start..start + phrase.len();
            if is_whole_phrase(text, &range) && !overlaps(&taken, &range) {
                taken.push(range.clone());
                matches.push((index, range));
            }
        }
    }
    matches.sort_by_key(|(_, range)| range.start);
    matches
}

fn check_prompt(
    prompt: &PromptSource,
    snapshot: Option<&SemanticSnapshot>,
    names: &[CharacterName],
    options: &PromptLintOptions,
    report: &mut CreativeLintReport,
) {
    let text = prompt.text.as_str();
    let length = text.trim().chars().count();
    if let Some(limit) = options.max_chars
        && length > limit
    {
        report.error(
            "prompt.too_long",
            prompt.line,
            "",
            format!("The prompt has {length} characters; the limit is {limit}"),
        );
    }
    if prompt.medium == PromptMedium::Text {
        return;
    }
    let mut hidden = dialogue_ranges(text);
    let folded = text.to_ascii_lowercase();
    check_cross_clip_phrases(prompt, &folded, &hidden, report);
    if prompt.medium == PromptMedium::Audio {
        return;
    }
    check_cut_times(prompt, &folded, &hidden, report);
    check_trigger_words(prompt, &folded, &hidden, report);
    let whole = 0..text.len();
    let mut references = Vec::new();
    let mut reported = BTreeSet::new();
    for reference in scan_references(text, from_ref(&whole)) {
        let span = reference.span();
        if !overlaps(&hidden, &span)
            && let Ok(target) = Target::parse(reference.text())
        {
            let line = prompt.line_at(span.start);
            if target.selector() == Some(SelectorValue::Name) && names_character(snapshot, &target)
            {
                report.warning(
                    DiagnosticCode::PROMPT_CHARACTER_NAME.as_str(),
                    line,
                    reference.text(),
                    format!(
                        "`{}` writes a character name outside dialogue; use `#image` and a visual role",
                        reference.text()
                    ),
                );
            } else if let Some(resolved) = snapshot.and_then(|snapshot| {
                resolve_in_scope(snapshot, &SymbolScope::Global, &target).ok()
            }) {
                for name in expanded_character_names(&resolved, names) {
                    if reported.insert((line, resolved.address().to_owned(), name.text.as_str())) {
                        report.warning(
                            DiagnosticCode::PROMPT_CHARACTER_NAME.as_str(),
                            line,
                            &name.text,
                            format!(
                                "`{}` is {}; `{}` expands to text with it, from `{}` in {}; write a visual role there",
                                name.text,
                                name.origin,
                                reference.text(),
                                resolved.address(),
                                resolved.definition().path()
                            ),
                        );
                    }
                }
            }
        }
        references.push(span);
    }
    hidden.extend(references);
    check_character_names(prompt, &hidden, names, report);
}

fn expanded_character_names<'a>(
    resolved: &ResolvedTarget,
    names: &'a [CharacterName],
) -> Vec<&'a CharacterName> {
    let mut texts = Vec::new();
    let expands_description = match resolved.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => true,
        SymbolCategory::Project
        | SymbolCategory::Media
        | SymbolCategory::Document
        | SymbolCategory::Section
        | SymbolCategory::GenerationNode
        | SymbolCategory::TimeMarker => false,
    };
    match resolved.target().selector() {
        Some(selector) => texts.extend(field_text(resolved, selector)),
        None if expands_description => {
            let description = resolved.description().unwrap_or_default();
            let checks_name = match resolved.entity_kind() {
                Some(EntityKind::Prop | EntityKind::Voice | EntityKind::Other) | None => true,
                Some(EntityKind::Location | EntityKind::Style) => description.is_empty(),
                Some(EntityKind::Character) => {
                    description.is_empty() && resolved.media().is_none()
                }
            };
            if checks_name {
                texts.push(resolved.display_name().to_owned());
            }
            texts.push(description.to_owned());
        }
        None => {}
    }
    let phrases = name_texts(names);
    texts
        .iter()
        .flat_map(|text| phrase_matches(text, &phrases, &dialogue_ranges(text)))
        .filter_map(|(index, _)| names.get(index))
        .collect()
}

fn name_texts(names: &[CharacterName]) -> Vec<&str> {
    names.iter().map(|name| name.text.as_str()).collect()
}

fn check_cross_clip_phrases(
    prompt: &PromptSource,
    folded: &str,
    hidden: &[Range<usize>],
    report: &mut CreativeLintReport,
) {
    let text = prompt.text.as_str();
    for (_, range) in phrase_matches(folded, &CROSS_CLIP_PHRASES, hidden) {
        let subject = text.get(range.clone()).unwrap_or_default();
        report.error(
            "prompt.cross_clip_reference",
            prompt.line_at(range.start),
            subject,
            format!(
                "`{subject}` points to text or a clip the model does not see; write the state out in full"
            ),
        );
    }
}

fn check_trigger_words(
    prompt: &PromptSource,
    folded: &str,
    hidden: &[Range<usize>],
    report: &mut CreativeLintReport,
) {
    let text = prompt.text.as_str();
    let triggers = TRIGGER_WORDS.map(|(phrase, _)| phrase);
    let mut reported = BTreeSet::new();
    for (index, range) in phrase_matches(folded, &triggers, hidden) {
        let line = prompt.line_at(range.start);
        let subject = text.get(range).unwrap_or_default();
        if let Some((_, replacement)) = TRIGGER_WORDS.get(index)
            && reported.insert((line, index))
        {
            report.warning(
                "prompt.trigger_word",
                line,
                subject,
                format!("`{subject}` triggers an unwanted look; write {replacement}"),
            );
        }
    }
}

fn check_character_names(
    prompt: &PromptSource,
    hidden: &[Range<usize>],
    names: &[CharacterName],
    report: &mut CreativeLintReport,
) {
    let mut reported = BTreeSet::new();
    for (index, range) in phrase_matches(&prompt.text, &name_texts(names), hidden) {
        let line = prompt.line_at(range.start);
        if let Some(name) = names.get(index)
            && reported.insert((line, index))
        {
            report.warning(
                DiagnosticCode::PROMPT_CHARACTER_NAME.as_str(),
                line,
                &name.text,
                format!(
                    "`{}` is {}; outside dialogue write a visual role",
                    name.text, name.origin
                ),
            );
        }
    }
}

fn names_character(snapshot: Option<&SemanticSnapshot>, target: &Target) -> bool {
    snapshot.is_none_or(|snapshot| {
        resolve_in_scope(snapshot, &SymbolScope::Global, target)
            .is_ok_and(|resolved| resolved.entity_kind() == Some(EntityKind::Character))
    })
}

fn timestamp_ms(text: &str) -> Option<u64> {
    let (minutes, rest) = leading_number(text)?;
    let rest = rest.strip_prefix(':')?;
    let (seconds, tail) = leading_number(rest)?;
    if rest.len() - tail.len() != 2 || tail.starts_with(':') {
        return None;
    }
    let fraction = tail
        .strip_prefix('.')
        .unwrap_or_default()
        .chars()
        .take_while(char::is_ascii_digit)
        .chain("000".chars())
        .take(3)
        .collect::<String>();
    Some(u64::from(minutes) * 60_000 + u64::from(seconds) * 1000 + fraction.parse::<u64>().ok()?)
}

fn check_cut_times(
    prompt: &PromptSource,
    folded: &str,
    hidden: &[Range<usize>],
    report: &mut CreativeLintReport,
) {
    let after_at = |text: &str| {
        let text = text.trim_start_matches([' ', ':', '：', ',', '，']);
        timestamp_ms(
            text.strip_prefix("at ")
                .or_else(|| text.strip_prefix('在'))
                .unwrap_or(text)
                .trim_start(),
        )
    };
    let mut shots = Vec::new();
    for (start, marker) in folded.match_indices("[shot ") {
        let tail = folded.get(start + marker.len()..).unwrap_or_default();
        if let Some((number, rest)) = leading_number(tail)
            && let Some(rest) = rest.strip_prefix(']')
            && let Some(time) = after_at(rest)
        {
            shots.push((start, format!("[Shot {number}]"), time));
        }
    }
    let mut marks = Vec::new();
    let mut offset = 0;
    for line in folded.split_inclusive('\n') {
        let indented = line.trim_start();
        if let Some(time) = after_at(indented) {
            marks.push((
                offset + line.len() - indented.len(),
                "This time".to_owned(),
                time,
            ));
        }
        offset += line.len();
    }
    for sequence in [shots, marks] {
        let mut previous: Option<u64> = None;
        for (start, label, time) in sequence {
            if overlaps(hidden, &(start..start + 1)) {
                continue;
            }
            if let Some(last) = previous.filter(|last| time > 0 && time <= *last) {
                report.error(
                    "prompt.cut_times",
                    prompt.line_at(start),
                    &label,
                    format!(
                        "{label} is at {}, not after the previous cut at {}; cut times must increase",
                        seconds(time),
                        seconds(last)
                    ),
                );
            }
            previous = Some(time);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::compiler::{parse_source, update_snapshot};
    use crate::contracts::{SemanticUpdate, SourceFile};

    const SEEDED_SCRIPT: &str =
        include_str!("../../../docs/skill-evals/trial-a-fixtures/seeded-script-errors.md");
    const SEEDED_STORYBOARD: &str =
        include_str!("../../../docs/skill-evals/trial-a-fixtures/seeded-storyboard-errors.md");
    const SEEDED_PROMPTS: &str =
        include_str!("../../../docs/skill-evals/trial-a-fixtures/seeded-prompt-errors.xml");
    const FIXTURE_SCRIPT: &str = include_str!("../../../docs/skill-evals/fixture/docs/ep01-script.md");
    const FIXTURE_NODE: &str =
        include_str!("../../../docs/skill-evals/fixture/canvases/ep01/nodes/shot01.xml");
    const FIXTURE_ENTITIES: [(&str, &str); 4] = [
        (
            "entities/chenhao.xml",
            include_str!("../../../docs/skill-evals/fixture/entities/chenhao.xml"),
        ),
        (
            "entities/linyue.xml",
            include_str!("../../../docs/skill-evals/fixture/entities/linyue.xml"),
        ),
        (
            "entities/platform.xml",
            include_str!("../../../docs/skill-evals/fixture/entities/platform.xml"),
        ),
        (
            "entities/suqing.xml",
            include_str!("../../../docs/skill-evals/fixture/entities/suqing.xml"),
        ),
    ];
    const BOARD_HEADER: &str = "| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n";

    fn fixture_snapshot() -> SemanticSnapshot {
        let update = FIXTURE_ENTITIES
            .into_iter()
            .fold(SemanticUpdate::new(), |update, (path, source)| {
                update.with_file(parse_source(
                    SourceFile::new(
                        path.to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(source.as_bytes()),
                    ),
                    None,
                ))
            });
        update_snapshot(None, update)
    }

    fn located(report: &CreativeLintReport) -> Vec<(usize, &str)> {
        report
            .findings
            .iter()
            .map(|finding| (finding.line, finding.code.as_str()))
            .collect()
    }

    #[test]
    fn seeded_script_errors_are_found_and_nothing_else() {
        let report = lint_script(SEEDED_SCRIPT, &[]);
        assert_eq!(
            located(&report),
            [
                (26, "script.scene_header"),
                (44, "script.cast_mismatch"),
                (46, "script.scene_sequence"),
                (62, "script.dialogue_length"),
                (64, "script.action_length"),
                (72, "script.forbidden_tag"),
                (74, "script.forbidden_tag"),
                (80, "script.similar_location"),
                (82, "script.similar_character"),
            ]
        );
        let messages = report
            .findings
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>();
        assert!(messages[1].contains("老吴"));
        assert!(messages[2].contains("expected 1-4"));
        assert!(messages[3].contains("51 characters"));
        assert!(messages[4].contains("101 characters"));
        assert!(messages[5].contains("[BGM]"));
        assert!(messages[6].contains("[特写]"));
        assert!(messages[7].contains("旧仓房") && messages[7].contains("旧仓库"));
        assert!(messages[8].contains("小洲") && messages[8].contains("小周"));
    }

    #[test]
    fn seeded_storyboard_errors_are_found_and_nothing_else() {
        let snapshot = fixture_snapshot();
        let report = lint_storyboard(
            SEEDED_STORYBOARD,
            Some(&snapshot),
            Some(FIXTURE_SCRIPT),
            &StoryboardLintOptions::default(),
        );
        assert_eq!(
            located(&report),
            [
                (10, "storyboard.total_duration"),
                (14, "storyboard.dialogue_missing"),
                (18, "storyboard.dialogue_duplicated"),
                (19, "storyboard.opening_mismatch"),
                (20, "storyboard.opening_missing"),
                (21, "storyboard.clip_over_limit"),
                (22, "storyboard.clip_over_limit"),
                (23, "project_model.ref.root_missing"),
                (27, "storyboard.columns_missing"),
            ]
        );
        assert_eq!(
            report
                .findings
                .iter()
                .map(|finding| finding.subject.as_deref())
                .collect::<Vec<_>>(),
            [
                Some("60s"),
                Some("林月：好。"),
                Some("陈浩：别走了。"),
                Some("S04"),
                Some("S05"),
                Some("shot06"),
                Some("shot06"),
                Some("@{station-clock}"),
                Some("画面任务"),
            ]
        );
        assert!(report.findings[0].message.contains("20% over"));
        assert!(report.findings[5].message.contains("17s"));
        assert!(report.unchecked.is_empty());
    }

    #[test]
    fn seeded_prompt_errors_are_found_and_nothing_else() {
        let snapshot = fixture_snapshot();
        let report = lint_prompt(SEEDED_PROMPTS, Some(&snapshot), &PromptLintOptions::default());
        let name = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        assert_eq!(
            located(&report),
            [
                (37, name),
                (38, name),
                (49, name),
                (59, "prompt.cross_clip_reference"),
                (72, "prompt.cross_clip_reference"),
                (94, "prompt.cut_times"),
                (110, "prompt.trigger_word"),
                (112, "prompt.trigger_word"),
            ]
        );
        assert_eq!(
            report
                .findings
                .iter()
                .map(|finding| finding.subject.as_deref())
                .collect::<Vec<_>>(),
            [
                Some("林月"),
                Some("老陈"),
                Some("@{chenhao#name}"),
                Some("承接上一镜"),
                Some("same as above"),
                Some("[Shot 3]"),
                Some("softly"),
                Some("God rays"),
            ]
        );
        assert!(report.unchecked.is_empty());
    }

    #[test]
    fn the_evaluation_project_has_no_findings() {
        let snapshot = fixture_snapshot();
        let script = lint_script(FIXTURE_SCRIPT, &[]);
        assert!(script.findings.is_empty(), "{script:?}");
        let node = lint_prompt(FIXTURE_NODE, Some(&snapshot), &PromptLintOptions::default());
        assert!(node.findings.is_empty(), "{node:?}");
    }

    #[test]
    fn similar_names_listed_together_are_different_people() {
        let markdown = "1-1 日 · 内 东仓库\n人物：小周、小洲\n小周：走。\n\n1-2 日 · 内 西仓库\n人物：小周、小洲\n";
        let report = lint_script(markdown, &[]);
        assert!(report.findings.is_empty(), "{report:?}");
    }

    #[test]
    fn other_scripts_of_the_project_establish_names() {
        let first = "1-1 日 · 内 码头\n人物：小周\n\n1-2 夜 · 内 码头\n人物：小周\n";
        let second = "2-1 日 · 内 码头\n人物：小洲\n";
        assert!(lint_script(second, &[]).findings.is_empty());
        assert_eq!(
            located(&lint_script(second, &[first])),
            [(2, "script.similar_character")]
        );
    }

    #[test]
    fn a_line_split_across_two_rows_is_covered() {
        let script = "1-1 日 · 内 码头\n人物：小周\n小周：你先回去吧，我再等一会儿。\n";
        let markdown = format!(
            "{BOARD_HEADER}| S01 | shot01 / 首帧 | 4s | 开场 | 他要留下 | 中景 | 小周站着 | 说话 | 小周站着 | 小周：你先回去吧， | 无 |\n| S02 | shot02 / 首帧 | 4s | 切镜头 | 他要留下 | 近景 | 小周站着 | 说话 | 小周站着 | 小周：我再等一会儿。 | 无 |\n"
        );
        let report = lint_storyboard(
            &markdown,
            None,
            Some(script),
            &StoryboardLintOptions::default(),
        );
        assert!(report.findings.is_empty(), "{report:?}");
        assert_eq!(
            report.unchecked,
            [
                "total duration: no target duration was given",
                "references: no project snapshot",
            ]
        );
    }

    #[test]
    fn plain_prompt_drafts_and_broken_files_are_reported() {
        let draft = lint_prompt("她站着。\n同上。", None, &PromptLintOptions::default());
        assert_eq!(located(&draft), [(2, "prompt.cross_clip_reference")]);
        assert_eq!(draft.unchecked, ["character names: no project snapshot"]);
        let broken = lint_prompt(
            "<video-gen>\n<prompt>a</video-gen>",
            None,
            &PromptLintOptions::default(),
        );
        assert_eq!(located(&broken), [(2, DiagnosticCode::INVALID_XML.as_str())]);
    }

    const CAST_SCRIPT: &str = "1-1 日 · 内 码头\n人物：周小舟\n周小舟：走。\n";

    #[test]
    fn prompts_are_checked_for_script_cast_and_names_in_expanded_text() {
        let room = r#"<entity id="room" kind="location" name="候车室">
  <variant id="default" name="默认">
    <desc>墙上贴着林月和老陈的合影，周小舟的帽子挂在门后，牌子写着“苏晴”。</desc>
  </variant>
</entity>"#;
        let cat = r#"<entity id="cat" kind="other" name="林月的猫">
  <variant id="default" name="默认">
    <desc>橘色短毛猫。</desc>
  </variant>
</entity>"#;
        let update = [("entities/room.xml", room), ("entities/cat.xml", cat)]
            .into_iter()
            .fold(SemanticUpdate::new(), |update, (path, source)| {
                update.with_file(parse_source(
                    SourceFile::new(
                        path.to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(source.as_bytes()),
                    ),
                    None,
                ))
            });
        let snapshot = update_snapshot(Some(&fixture_snapshot()), update);
        let name = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        let prompt = "周小舟推门。\n“周小舟，走。”\n@{room}\n“@{room#desc}”";
        let report = lint_prompt_with_scripts(
            prompt,
            Some(&snapshot),
            &[CAST_SCRIPT],
            &PromptLintOptions::default(),
        );
        assert_eq!(
            located(&report),
            [(1, name), (3, name), (3, name), (3, name)],
            "{report:?}"
        );
        assert_eq!(
            report
                .findings
                .iter()
                .map(|finding| finding.subject.as_deref())
                .collect::<Vec<_>>(),
            [Some("周小舟"), Some("林月"), Some("老陈"), Some("周小舟")]
        );
        assert!(report.findings.iter().skip(1).all(|finding| {
            finding.message.contains("`room`") && finding.message.contains("entities/room.xml")
        }));
        let without_scripts = lint_prompt(prompt, Some(&snapshot), &PromptLintOptions::default());
        assert_eq!(located(&without_scripts), [(3, name), (3, name)]);
        let named = lint_prompt("@{cat}", Some(&snapshot), &PromptLintOptions::default());
        assert_eq!(located(&named), [(1, name)]);
        assert!(named.findings[0].message.contains("entities/cat.xml"));
    }

    #[test]
    fn entities_are_checked_for_character_names_wording_and_long_styles() {
        assert_eq!(
            CreativeLintCategory::parse(CreativeLintCategory::Entity.as_str()),
            Some(CreativeLintCategory::Entity)
        );
        let snapshot = fixture_snapshot();
        let name = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        for kind in ["location", "prop"] {
            let entity = format!(
                "<entity id=\"thing\" kind=\"{kind}\"\n  name=\"林月的旧物\">\n  <variant id=\"default\" name=\"默认\">\n    <desc>同上。\n老陈留下的，\n周小舟用过，带光晕。</desc>\n  </variant>\n  <variant id=\"clean\" name=\"干净\">\n    <desc>木质表面。</desc>\n  </variant>\n</entity>"
            );
            let report = lint_entity(&entity, Some(&snapshot), &[CAST_SCRIPT]);
            assert_eq!(report.category, CreativeLintCategory::Entity);
            assert_eq!(
                located(&report),
                [
                    (2, name),
                    (4, "prompt.cross_clip_reference"),
                    (5, name),
                    (6, "prompt.trigger_word"),
                    (6, name),
                ],
                "{report:?}"
            );
        }
        let style = |default: &str| {
            format!(
                "<entity id=\"ink\" kind=\"style\" name=\"水墨\">\n  <variant id=\"default\" name=\"默认\">\n    <desc>{default}</desc>\n  </variant>\n  <variant id=\"bible\" name=\"细则\">\n    <desc>{}林月</desc>\n  </variant>\n</entity>",
                "墨".repeat(STYLE_DEFAULT_MAX_CHARS)
            )
        };
        let long = style(&"墨".repeat(STYLE_DEFAULT_MAX_CHARS + 1));
        assert_eq!(
            located(&lint_entity(&long, Some(&snapshot), &[])),
            [
                (3, DiagnosticCode::STYLE_DEFAULT_LONG.as_str()),
                (6, name),
            ]
        );
        assert_eq!(
            located(&lint_entity(&style("淡墨"), Some(&snapshot), &[])),
            [(6, name)]
        );
        for (source, line) in [("<entity>\n<desc></entity>", 2), ("<style />", 1)] {
            assert_eq!(
                located(&lint_entity(source, Some(&snapshot), &[])),
                [(line, DiagnosticCode::INVALID_XML.as_str())]
            );
        }
    }
}
