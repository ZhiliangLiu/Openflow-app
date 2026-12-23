use std::iter;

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
    fn from_cells(cells: &[String], columns: &[usize]) -> Option<Self> {
        if cells.iter().all(String::is_empty) {
            return None;
        }
        let mut values = columns
            .iter()
            .map(|column| cells.get(*column).cloned().unwrap_or_default());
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

fn storyboard_columns(header: &[String]) -> Option<Vec<usize>> {
    let header = header
        .iter()
        .map(|cell| column_name(cell))
        .collect::<Vec<_>>();
    COLUMN_NAMES
        .iter()
        .map(|names| header.iter().position(|cell| names.contains(&cell.as_str())))
        .collect()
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

pub fn parse_storyboard_rows(markdown: &str) -> Vec<StoryboardRow> {
    let mut rows = Vec::new();
    let mut open_fence: Option<(char, usize)> = None;
    let mut columns: Option<Vec<usize>> = None;
    let mut lines = markdown.lines().map(str::trim).peekable();
    while let Some(line) = lines.next() {
        let fence = code_fence(line);
        if let Some((marker, length)) = open_fence {
            if fence.is_some_and(|(other, count)| other == marker && count >= length) {
                open_fence = None;
            }
            continue;
        }
        open_fence = fence;
        if fence.is_some() || !line.contains('|') {
            columns = None;
            continue;
        }
        let cells = table_cells(line);
        if let Some(columns) = &columns {
            rows.extend(StoryboardRow::from_cells(&cells, columns));
        } else if lines.peek().is_some_and(|next| is_delimiter_row(next)) {
            columns = storyboard_columns(&cells);
            if columns.is_some() {
                lines.next();
            }
        }
    }
    rows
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
}
