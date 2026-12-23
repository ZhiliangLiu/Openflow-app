use std::collections::BTreeSet;
use std::iter;
use std::mem;

use crate::contracts::SymbolId;

const COLUMN_NAMES: [&[&str]; 11] = [
    &["镜号", "shot", "shotnumber", "shotid"],
    &[
        "片段/生成方式",
        "clip/inputmode",
        "clipandinputmode",
        "clip/generationmode",
        "clip/generationmethod",
    ],
    &["时长", "duration"],
    &["接上一镜", "join"],
    &["画面任务", "viewingtask", "visualtask"],
    &["镜头", "camera"],
    &["开始状态", "openingstate", "startstate"],
    &["画面与动作", "pictureandaction", "action"],
    &["结束状态", "endingstate", "endstate"],
    &["台词/声音", "dialogue/sound", "dialogue/audio"],
    &["关联资产", "assets", "linkedassets", "relatedassets"],
];
const COLUMN_PREFIXES: [(usize, &[&str]); 5] = [
    (SHOT_COLUMN, &["镜号", "shot"]),
    (CLIP_COLUMN, &["片段", "clip", "segment"]),
    (JOIN_COLUMN, &["接上一镜", "join"]),
    (OPENING_COLUMN, &["开始状态", "openingstate", "startstate"]),
    (ENDING_COLUMN, &["结束状态", "endingstate", "endstate"]),
];
const SHOT_COLUMN: usize = 0;
const CLIP_COLUMN: usize = 1;
const JOIN_COLUMN: usize = 3;
const OPENING_COLUMN: usize = 6;
const ENDING_COLUMN: usize = 8;
const MINIMUM_RECOGNIZED_COLUMNS: usize = 6;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct StoryboardRow {
    pub shot_id: String,
    pub clip_node_id: Option<SymbolId>,
    pub input_mode: String,
    pub duration: String,
    pub join: String,
    pub visual_task: String,
    pub camera: String,
    pub opening_state: String,
    pub action: String,
    pub ending_state: String,
    pub audio_dialogue: String,
    pub assets: String,
}

impl StoryboardRow {
    fn from_cells(cells: &[String], columns: &[Option<usize>]) -> Option<Self> {
        if cells.iter().all(String::is_empty) {
            return None;
        }
        let mut values = columns.iter().map(|column| column_cell(cells, *column));
        let mut next = || values.next().unwrap_or_default();
        let shot_id = next();
        let (clip_node_id, input_mode) = parse_clip_cell(&next());
        Some(Self {
            shot_id,
            clip_node_id,
            input_mode,
            duration: next(),
            join: next(),
            visual_task: next(),
            camera: next(),
            opening_state: next(),
            action: next(),
            ending_state: next(),
            audio_dialogue: next(),
            assets: next(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoryboardRowJoin {
    Opening,
    Continue,
    Cut,
    Skip,
}

impl StoryboardRowJoin {
    pub fn parse(cell: &str) -> Option<Self> {
        if cell.starts_with('{') {
            return None;
        }
        let cell = cell.to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|needle| cell.contains(needle));
        if has(&["跳时间", "skip"]) {
            Some(Self::Skip)
        } else if has(&["接着演", "继续", "continue"]) {
            Some(Self::Continue)
        } else if has(&["切镜头", "cut"]) {
            Some(Self::Cut)
        } else if has(&["开场", "open"]) {
            Some(Self::Opening)
        } else {
            None
        }
    }

    pub fn keeps_time(self) -> bool {
        match self {
            Self::Continue | Self::Cut => true,
            Self::Opening | Self::Skip => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParsedStoryboardRow {
    pub line: usize,
    pub aligned: bool,
    pub row: StoryboardRow,
    pub raw_clip: String,
    pub duration_ms: Option<u64>,
    pub join_kind: Option<StoryboardRowJoin>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParsedStoryboardTable {
    pub header_line: usize,
    pub missing_columns: Vec<&'static str>,
    pub rows: Vec<ParsedStoryboardRow>,
    has_standard_header: bool,
}

impl ParsedStoryboardTable {
    pub fn has_column(&self, name: &str) -> bool {
        !self.missing_columns.contains(&name)
    }

    pub fn has_states(&self) -> bool {
        self.has_column("开始状态") && self.has_column("结束状态")
    }
}

fn column_cell(cells: &[String], column: Option<usize>) -> String {
    column
        .and_then(|column| cells.get(column))
        .cloned()
        .unwrap_or_default()
}

fn parse_clip_cell(cell: &str) -> (Option<SymbolId>, String) {
    let (node, mode) = cell.split_once(['/', '／']).unwrap_or((cell, ""));
    let node = node.trim_matches(|character: char| {
        character.is_whitespace() || matches!(character, '`' | '*')
    });
    (SymbolId::parse(node).ok(), mode.trim().to_owned())
}

fn table_cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let mut characters = line.strip_prefix('|').unwrap_or(line).chars().peekable();
    let mut cells = Vec::new();
    let mut cell = String::new();
    while let Some(character) = characters.next() {
        if character == '\\' && characters.next_if_eq(&'|').is_some() {
            cell.push('|');
        } else if character == '|' {
            cells.push(cell.trim().to_owned());
            cell.clear();
        } else {
            cell.push(character);
        }
    }
    if !cell.trim().is_empty() {
        cells.push(cell.trim().to_owned());
    }
    cells
}

fn is_delimiter_row(line: &str) -> bool {
    let cells = table_cells(line);
    line.contains('|')
        && !cells.is_empty()
        && cells.iter().all(|cell| {
            cell.contains('-') && cell.chars().all(|character| matches!(character, '-' | ':'))
        })
}

fn column_name(cell: &str) -> String {
    cell.split(['(', '（'])
        .next()
        .unwrap_or_default()
        .replace('／', "/")
        .replace('&', "and")
        .chars()
        .filter(|character| !character.is_whitespace() && !matches!(character, '*' | '`'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn exact_column(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|cell| names.contains(&cell.as_str()))
}

fn storyboard_columns(header: &[String]) -> Vec<Option<usize>> {
    COLUMN_NAMES
        .iter()
        .enumerate()
        .map(|(column, names)| {
            exact_column(header, names).or_else(|| {
                let (_, prefixes) = COLUMN_PREFIXES
                    .iter()
                    .find(|(prefixed, _)| *prefixed == column)?;
                header
                    .iter()
                    .position(|cell| prefixes.iter().any(|prefix| cell.starts_with(prefix)))
            })
        })
        .collect()
}

fn is_storyboard_header(columns: &[Option<usize>]) -> bool {
    let has = |column: usize| columns.get(column).is_some_and(Option::is_some);
    has(SHOT_COLUMN)
        && ((has(OPENING_COLUMN) && has(ENDING_COLUMN))
            || columns.iter().flatten().count() >= MINIMUM_RECOGNIZED_COLUMNS)
}

fn code_fence(line: &str) -> Option<(char, usize)> {
    let marker = line
        .chars()
        .next()
        .filter(|character| matches!(character, '`' | '~'))?;
    let length = line
        .chars()
        .take_while(|character| *character == marker)
        .count();
    (length >= 3).then_some((marker, length))
}

#[derive(Default)]
pub(crate) struct CodeFence(Option<(char, usize)>);

impl CodeFence {
    pub(crate) fn hides(&mut self, line: &str) -> bool {
        let fence = code_fence(line);
        let Some((marker, length)) = self.0 else {
            self.0 = fence;
            return fence.is_some();
        };
        if fence.is_some_and(|(other, count)| other == marker && count >= length) {
            self.0 = None;
        }
        true
    }
}

pub fn parse_storyboard_tables(markdown: &str) -> Vec<ParsedStoryboardTable> {
    let mut tables: Vec<ParsedStoryboardTable> = Vec::new();
    let mut fence = CodeFence::default();
    let mut layout: Option<(usize, Vec<Option<usize>>)> = None;
    let mut lines = (1usize..)
        .zip(markdown.lines().map(str::trim))
        .peekable();
    while let Some((line_number, line)) = lines.next() {
        if fence.hides(line) || !line.contains('|') {
            layout = None;
            continue;
        }
        if is_delimiter_row(line) {
            continue;
        }
        let cells = table_cells(line);
        if let Some((width, columns)) = &layout {
            if let Some(table) = tables.last_mut()
                && let Some(row) = StoryboardRow::from_cells(&cells, columns)
            {
                table.rows.push(ParsedStoryboardRow {
                    line: line_number,
                    aligned: cells.len() == *width,
                    raw_clip: column_cell(&cells, columns.get(CLIP_COLUMN).copied().flatten()),
                    duration_ms: parse_duration_ms(&row.duration),
                    join_kind: StoryboardRowJoin::parse(&row.join),
                    row,
                });
            }
            continue;
        }
        let header = cells
            .iter()
            .map(|cell| column_name(cell))
            .collect::<Vec<_>>();
        let columns = storyboard_columns(&header);
        if !is_storyboard_header(&columns) {
            continue;
        }
        tables.push(ParsedStoryboardTable {
            header_line: line_number,
            missing_columns: COLUMN_NAMES
                .iter()
                .zip(&columns)
                .filter(|(_, column)| column.is_none())
                .filter_map(|(names, _)| names.first().copied())
                .collect(),
            rows: Vec::new(),
            has_standard_header: COLUMN_NAMES
                .iter()
                .all(|names| exact_column(&header, names).is_some())
                && lines
                    .peek()
                    .is_some_and(|(_, next)| is_delimiter_row(next)),
        });
        layout = Some((cells.len(), columns));
    }
    tables
}

pub fn parse_storyboard_rows(markdown: &str) -> Vec<StoryboardRow> {
    parse_storyboard_tables(markdown)
        .into_iter()
        .filter(|table| table.has_standard_header)
        .flat_map(|table| table.rows)
        .map(|row| row.row)
        .collect()
}

pub(crate) fn parse_duration_ms(text: &str) -> Option<u64> {
    let text = text.split(['(', '（']).next()?.to_lowercase();
    let mut rest = text.trim_matches(|character: char| {
        character.is_whitespace() || matches!(character, '*' | '`' | '约' | '~' | '～' | '≈')
    });
    let mut total = 0.0_f64;
    while !rest.is_empty() {
        let number_end = rest
            .find(|character: char| !character.is_ascii_digit() && character != '.')
            .unwrap_or(rest.len());
        let (number, tail) = rest.split_at(number_end);
        let tail = tail.trim_start();
        let unit_end = tail
            .find(|character: char| character.is_ascii_digit() || character.is_whitespace())
            .unwrap_or(tail.len());
        let (unit, next) = tail.split_at(unit_end);
        let unit_ms: f64 = match unit {
            "" if next.is_empty() => 1000.0,
            "ms" | "毫秒" => 1.0,
            "s" | "sec" | "secs" | "second" | "seconds" | "秒" | "秒钟" => 1000.0,
            "m" | "min" | "mins" | "minute" | "minutes" | "分" | "分钟" => 60_000.0,
            _ => return None,
        };
        total += number.parse::<f64>().ok()? * unit_ms;
        rest = next.trim_start();
    }
    let milliseconds = total.round();
    (milliseconds.is_finite() && milliseconds >= 1.0).then_some(milliseconds as u64)
}

pub(crate) fn is_han(character: char) -> bool {
    matches!(character, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

fn state_words(state: &str) -> BTreeSet<String> {
    let mut words = BTreeSet::new();
    let mut previous = None;
    let mut word = String::new();
    for character in state.to_lowercase().chars().chain(iter::once(' ')) {
        if character.is_alphanumeric() && !is_han(character) {
            word.push(character);
        } else if word.chars().count() > 2 {
            words.insert(mem::take(&mut word));
        } else {
            word.clear();
        }
        let han = Some(character).filter(|character| is_han(*character));
        if let (Some(left), Some(right)) = (previous, han) {
            words.insert(format!("{left}{right}"));
        }
        previous = han;
    }
    words
}

pub fn states_match(ending: &str, opening: &str) -> bool {
    const CONTRASTS: [&[&[&str]]; 2] = [
        &[
            &["站在", "站着", "站立", "stands", "standing"],
            &["坐", "sits", "sitting", "seated"],
            &["躺", "lies", "lying"],
            &["跪", "kneels", "kneeling"],
            &["蹲", "crouches", "crouching"],
        ],
        &[&["左", "left"], &["右", "right"]],
    ];
    const SHARED_WORDS_PERCENT: usize = 20;
    let is_reference = |state: &str| {
        let state = state.to_lowercase();
        !state.chars().any(char::is_alphanumeric)
            || ["同上", "接上一镜", "承接上一镜", "same as"]
                .iter()
                .any(|prefix| state.starts_with(prefix))
    };
    if is_reference(ending) || is_reference(opening) {
        return true;
    }
    let ending_words = state_words(ending);
    let opening_words = state_words(opening);
    let options = |state: &str, words: &BTreeSet<String>, group: &[&[&str]]| {
        group
            .iter()
            .enumerate()
            .filter(|(_, names)| {
                names.iter().any(|name| {
                    if name.is_ascii() {
                        words.contains(*name)
                    } else {
                        state.contains(name)
                    }
                })
            })
            .map(|(index, _)| index)
            .collect::<BTreeSet<_>>()
    };
    let contradicts = CONTRASTS.iter().any(|group| {
        let left = options(ending, &ending_words, group);
        let right = options(opening, &opening_words, group);
        !left.is_empty() && !right.is_empty() && left.is_disjoint(&right)
    });
    let shorter = ending_words.len().min(opening_words.len());
    let shared = ending_words.intersection(&opening_words).count();
    !contradicts && shared * 100 >= shorter * SHARED_WORDS_PERCENT
}

pub fn storyboard_clip_rows(markdown: &str, clip_node_id: &SymbolId) -> Vec<StoryboardRow> {
    parse_storyboard_rows(markdown)
        .into_iter()
        .filter(|row| row.clip_node_id.as_ref() == Some(clip_node_id))
        .collect()
}

pub fn storyboard_rows_digest(rows: &[StoryboardRow]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openflow.storyboard-rows.v1");
    for row in rows {
        let clip = row.clip_node_id.as_ref().map_or("", SymbolId::as_str);
        for value in iter::once(clip).chain([
            row.shot_id.as_str(),
            &row.input_mode,
            &row.duration,
            &row.join,
            &row.visual_task,
            &row.camera,
            &row.opening_state,
            &row.action,
            &row.ending_state,
            &row.audio_dialogue,
            &row.assets,
        ]) {
            hasher.update(&(value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
        }
    }
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STORYBOARD: &str = r#"---
id: ep01-storyboard
kind: storyboard
name: Episode 1
---

## Platform

| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| S01 | shot01 / 文生 | 4s | 开场 | 看懂车站已空 | 全景/正面 · 固定 | 空站台 | 雨落下 | 空站台 | 雨声 | @{platform} |
| S02 | `shot02` / 首帧 | 3s | 切镜头 | 看懂她在等人 | 中景/侧面 · 固定 | 她坐在长椅左侧 | 她抬头 \| 转身 | 她看向右侧 | 末班车走了。 | @{linxiao} |
| S03 | shot02／首帧 | 5s | 切镜头 | | 近景 | 她看向右侧 | 他走近 | 他站在她身后 | | @{zhou} |

A closing note.
"#;

    fn node(value: &str) -> SymbolId {
        SymbolId::parse(value).expect("node id")
    }

    #[test]
    fn storyboard_rows_of_one_clip_are_matched_by_node_id() {
        assert_eq!(parse_storyboard_rows(STORYBOARD).len(), 3);
        let rows = storyboard_clip_rows(STORYBOARD, &node("shot02"));
        assert_eq!(
            rows.first(),
            Some(&StoryboardRow {
                shot_id: "S02".to_owned(),
                clip_node_id: Some(node("shot02")),
                input_mode: "首帧".to_owned(),
                duration: "3s".to_owned(),
                join: "切镜头".to_owned(),
                visual_task: "看懂她在等人".to_owned(),
                camera: "中景/侧面 · 固定".to_owned(),
                opening_state: "她坐在长椅左侧".to_owned(),
                action: "她抬头 | 转身".to_owned(),
                ending_state: "她看向右侧".to_owned(),
                audio_dialogue: "末班车走了。".to_owned(),
                assets: "@{linxiao}".to_owned(),
            })
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].shot_id, "S03");
        assert_eq!(rows[1].visual_task, "");
        assert_eq!(rows[1].audio_dialogue, "");
        assert!(storyboard_clip_rows(STORYBOARD, &node("shot0")).is_empty());
    }

    #[test]
    fn english_storyboard_headers_are_accepted() {
        let markdown = "| Shot number | Clip / input mode | Duration | Join | Viewing task | Camera | Opening state | Picture & action | Ending state | Dialogue / sound | Assets |\n|---|---|---|---|---|---|---|---|---|---|---|\n| S01 | shot01 / first frame | 4s | Cut | She waits | Wide | Seated | Stands | Standing | Rain | @{lan} |\n";
        let rows = storyboard_clip_rows(markdown, &node("shot01"));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].input_mode, "first frame");
        assert_eq!(rows[0].action, "Stands");
        assert_eq!(rows[0].assets, "@{lan}");
    }

    #[test]
    fn unreliable_tables_and_clip_cells_match_no_node() {
        let fenced = format!("````markdown\n```\n{STORYBOARD}\n````\n");
        assert!(parse_storyboard_rows(&fenced).is_empty());
        assert!(parse_storyboard_rows(&STORYBOARD.replace("| 关联资产 |", "| 备注 |")).is_empty());
        for cell in ["首帧", "{视频节点 ID} / 首帧", "同上", ""] {
            let rows = parse_storyboard_rows(&STORYBOARD.replace("shot01 / 文生", cell));
            assert_eq!(rows.len(), 3, "{cell}");
            assert_eq!(rows[0].clip_node_id, None, "{cell}");
        }
    }

    #[test]
    fn storyboard_digest_follows_only_the_rows_of_the_clip() {
        let digest = |markdown: &str| {
            storyboard_rows_digest(&storyboard_clip_rows(markdown, &node("shot02")))
        };
        let original = digest(STORYBOARD);
        assert_eq!(original, digest(&STORYBOARD.replace("雨落下", "雨停了")));
        assert_ne!(original, digest(&STORYBOARD.replace("他走近", "他离开")));
    }

    #[test]
    fn states_match_unless_they_contradict_or_share_nothing() {
        assert!(states_match("林晓站在门口左侧", "林晓站在门口，左侧，手握信封"));
        assert!(states_match("林晓站在左侧", "同上"));
        assert!(states_match("—", "林晓站在左侧"));
        assert!(!states_match("林晓站在窗边", "林晓坐在窗边"));
        assert!(!states_match("林晓在画面左侧", "林晓在画面右侧"));
        assert!(!states_match("车灯熄灭", "人群举起雨伞"));
        assert!(states_match(
            "The woman stands frame left, letter in hand",
            "The woman is standing frame left holding the letter"
        ));
        assert!(!states_match(
            "The woman stands at the door",
            "The woman sits at the door"
        ));
    }

    #[test]
    fn incomplete_tables_name_their_missing_columns_once() {
        let table = "| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n| S01 | shot01 / 首帧 | 4.5s | 接着演 | 中景 | 站着 | 走 | 坐下 | 无 | 无 |\n| S02 | shot02 | 4秒 | cut |\n";
        let markdown = format!("# Board\n\n```\n{table}```\n\n{table}\n| 镜号 | 备注 |\n| --- | --- |\n| S01 | x |\n");
        let tables = parse_storyboard_tables(&markdown);
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].header_line, 10);
        assert_eq!(tables[0].missing_columns, ["画面任务"]);
        assert_eq!(
            tables[0]
                .rows
                .iter()
                .map(|row| (row.line, row.aligned, row.duration_ms, row.join_kind))
                .collect::<Vec<_>>(),
            [
                (12, true, Some(4500), Some(StoryboardRowJoin::Continue)),
                (13, false, Some(4000), Some(StoryboardRowJoin::Cut)),
            ]
        );
        assert_eq!(tables[0].rows[0].raw_clip, "shot01 / 首帧");
        assert_eq!(tables[0].rows[0].row.opening_state, "站着");
        assert!(parse_storyboard_rows(&markdown).is_empty());
    }

    #[test]
    fn durations_and_joins_accept_both_languages() {
        for (cell, expected) in [
            ("4s", Some(4000)),
            ("4.5 s", Some(4500)),
            ("50 秒", Some(50_000)),
            ("约 6秒（含停顿）", Some(6000)),
            ("1分30秒", Some(90_000)),
            ("5", Some(5000)),
            ("{秒}s", None),
            ("4-5s", None),
            ("0s", None),
            ("", None),
        ] {
            assert_eq!(parse_duration_ms(cell), expected, "{cell}");
        }
        for (cell, expected) in [
            ("继续", Some(StoryboardRowJoin::Continue)),
            ("Continue", Some(StoryboardRowJoin::Continue)),
            ("切镜头", Some(StoryboardRowJoin::Cut)),
            ("跳时间", Some(StoryboardRowJoin::Skip)),
            ("open", Some(StoryboardRowJoin::Opening)),
            ("{开场；接着演}", None),
            ("", None),
        ] {
            assert_eq!(StoryboardRowJoin::parse(cell), expected, "{cell}");
        }
    }
}
