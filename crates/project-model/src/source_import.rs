use crate::contracts::{MAX_REFERENCE_COUNT, SymbolId};
use crate::schema::{generate_id, transliterate};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt::{self, Display, Formatter};
use std::mem;

const SOURCE_DIRECTORY: &str = "docs/source";
const FALLBACK_SLUG: &str = "novel";
const MAX_SLUG_BYTES: usize = 40;
const MAX_TITLE_CHARACTERS: usize = 120;
const MAX_HEADING_CHARACTERS: usize = 80;
const MIN_CHAPTER_BYTES: usize = 8 * 1024;
const MAX_INDEX_BYTES: usize = 250 * 1024;
const DOCUMENT_OVERHEAD_BYTES: usize = 2 * 1024;
const SECTION_HEADING_BYTES: usize = 64;
const PARAGRAPH_SEPARATOR_BYTES: usize = 2;
const LANGUAGE_SAMPLE_CHARACTERS: usize = 4096;
const CHINESE_NUMERALS: &str = "零〇一二三四五六七八九十百千万两0123456789０１２３４５６７８９";
const CHINESE_SPECIAL_CHAPTERS: [&str; 6] = ["楔子", "序章", "引子", "前言", "尾声", "番外"];
const TITLE_SEPARATORS: &str = ":：.．·、-—–_(（[【《「|";
const PROSE_ENDINGS: [char; 7] = ['。', '，', '；', '、', '.', ',', ';'];
const SENTENCE_ENDINGS: &str = "。！？…”’」』）》：；—.!?\"'):;";
const ENGLISH_NUMBER_WORDS: [&str; 28] = [
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
];

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SourceImportOptions {
    pub max_chapter_bytes: usize,
    pub paragraphs_per_section: usize,
}

impl Default for SourceImportOptions {
    fn default() -> Self {
        Self {
            max_chapter_bytes: 180 * 1024,
            paragraphs_per_section: 6,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportedSourceChapter {
    pub chapter_number: usize,
    pub part_number: Option<usize>,
    pub doc_id: String,
    pub relative_path: String,
    pub title: String,
    pub source_start_line: usize,
    pub source_end_line: usize,
    pub character_count: usize,
    pub anchor_ids: Vec<String>,
    pub markdown: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NovelSourceImportPlan {
    pub slug: String,
    pub index_doc_id: String,
    pub index_path: String,
    pub index_markdown: String,
    pub chapters: Vec<ImportedSourceChapter>,
    pub total_characters: usize,
    pub total_source_lines: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceImportError {
    InvalidTitle,
    InvalidSlug { slug: String },
    InvalidOption {
        field: &'static str,
        minimum: usize,
    },
    EmptyText,
    TooManyChapters { documents: usize },
}

impl Display for SourceImportError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTitle => write!(
                formatter,
                "the title must have 1 to {MAX_TITLE_CHARACTERS} characters"
            ),
            Self::InvalidSlug { slug } => write!(
                formatter,
                "the slug \"{slug}\" must start with a-z, use only a-z, 0-9, _ and -, and have at most {MAX_SLUG_BYTES} characters"
            ),
            Self::InvalidOption { field, minimum } => {
                write!(formatter, "{field} must be at least {minimum}")
            }
            Self::EmptyText => write!(formatter, "the novel text is empty"),
            Self::TooManyChapters { documents } => write!(
                formatter,
                "the novel splits into {documents} documents, too many for one readable index; import it volume by volume with a separate slug for each"
            ),
        }
    }
}

impl std::error::Error for SourceImportError {}

struct Segment {
    title: Option<String>,
    heading: Option<usize>,
    start: usize,
    end: usize,
}

struct Paragraph {
    start_line: usize,
    end_line: usize,
    character_count: usize,
    markdown: String,
}

struct ChapterSource<'a> {
    novel_title: &'a str,
    slug: &'a str,
    number: usize,
    title: String,
    heading_line: Option<usize>,
    heading_characters: usize,
    paragraph_label: &'static str,
}

pub fn split_novel_to_source_documents(
    title: &str,
    slug: Option<&str>,
    raw_text: &str,
    options: &SourceImportOptions,
) -> Result<NovelSourceImportPlan, SourceImportError> {
    if options.max_chapter_bytes < MIN_CHAPTER_BYTES {
        return Err(SourceImportError::InvalidOption {
            field: "max_chapter_bytes",
            minimum: MIN_CHAPTER_BYTES,
        });
    }
    if options.paragraphs_per_section == 0 {
        return Err(SourceImportError::InvalidOption {
            field: "paragraphs_per_section",
            minimum: 1,
        });
    }
    let title = clean_title(title);
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARACTERS {
        return Err(SourceImportError::InvalidTitle);
    }
    let slug = resolve_slug(&title, slug)?;
    let text = raw_text
        .strip_prefix('\u{feff}')
        .unwrap_or(raw_text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines = text.lines().collect::<Vec<_>>();
    if lines.iter().all(|line| line.trim().is_empty()) {
        return Err(SourceImportError::EmptyText);
    }
    let is_chinese = title
        .chars()
        .chain(text.chars().take(LANGUAGE_SAMPLE_CHARACTERS))
        .any(|character| ('\u{4e00}'..='\u{9fff}').contains(&character));
    let headings = heading_titles(&lines, &title);
    let hard_wrapped = is_hard_wrapped(&lines, &headings);
    let segments = split_segments(&lines, headings);
    let has_chapters = segments.iter().any(|segment| segment.title.is_some());
    let content_bytes = options.max_chapter_bytes - DOCUMENT_OVERHEAD_BYTES;
    let mut chapters = Vec::new();
    let mut next_number = 1;
    for segment in segments {
        let paragraphs = collect_paragraphs(
            &lines,
            &segment,
            hard_wrapped,
            content_bytes - SECTION_HEADING_BYTES - PARAGRAPH_SEPARATOR_BYTES,
        );
        let is_preface = segment.title.is_none() && has_chapters;
        let number = if is_preface {
            0
        } else {
            let number = next_number;
            next_number += 1;
            number
        };
        let chapter = ChapterSource {
            novel_title: &title,
            slug: &slug,
            number,
            title: match segment.title {
                Some(chapter_title) => chapter_title,
                None if is_preface && is_chinese => "正文之前".to_owned(),
                None if is_preface => "Front matter".to_owned(),
                None => title.clone(),
            },
            heading_line: segment.heading.map(|index| index + 1),
            heading_characters: segment
                .heading
                .and_then(|index| lines.get(index))
                .map_or(0, |line| count_characters(line)),
            paragraph_label: if is_chinese { "段落" } else { "Paragraph" },
        };
        chapters.extend(chapter.documents(paragraphs, options.paragraphs_per_section, content_bytes));
    }
    let total_characters = chapters.iter().map(|chapter| chapter.character_count).sum();
    let index_doc_id = format!("{slug}-index");
    let index_markdown = render_index(&title, &index_doc_id, &chapters, lines.len(), is_chinese);
    if index_markdown.len() > MAX_INDEX_BYTES || chapters.len() > MAX_REFERENCE_COUNT {
        return Err(SourceImportError::TooManyChapters {
            documents: chapters.len(),
        });
    }
    Ok(NovelSourceImportPlan {
        index_path: format!("{SOURCE_DIRECTORY}/{index_doc_id}.md"),
        slug,
        index_doc_id,
        index_markdown,
        chapters,
        total_characters,
        total_source_lines: lines.len(),
    })
}

fn resolve_slug(title: &str, requested: Option<&str>) -> Result<String, SourceImportError> {
    if let Some(slug) = requested.map(str::trim).filter(|slug| !slug.is_empty()) {
        if slug.len() > MAX_SLUG_BYTES || SymbolId::parse(slug).is_err() {
            return Err(SourceImportError::InvalidSlug {
                slug: slug.to_owned(),
            });
        }
        return Ok(slug.to_owned());
    }
    if transliterate(title).is_none() {
        return Ok(FALLBACK_SLUG.to_owned());
    }
    let generated = generate_id(title, FALLBACK_SLUG, &BTreeSet::new());
    let generated = generated.as_str();
    Ok(generated
        .get(..MAX_SLUG_BYTES)
        .unwrap_or(generated)
        .trim_end_matches('-')
        .to_owned())
}

fn clean_title(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|character| !character.is_control())
        .collect()
}

fn count_characters(text: &str) -> usize {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .count()
}

fn heading_titles(lines: &[&str], novel_title: &str) -> Vec<Option<String>> {
    let mut fence = None;
    lines
        .iter()
        .map(|line| {
            let line = line.trim();
            match (fence, fence_marker(line)) {
                (None, Some((character, length, _))) => {
                    fence = Some((character, length));
                    None
                }
                (Some((open_character, open_length)), Some((character, length, true)))
                    if character == open_character && length >= open_length =>
                {
                    fence = None;
                    None
                }
                _ => chapter_title(line, fence.is_some(), novel_title),
            }
        })
        .collect()
}

fn fence_marker(line: &str) -> Option<(char, usize, bool)> {
    let character = line.chars().next()?;
    if !matches!(character, '`' | '~') {
        return None;
    }
    let rest = line.trim_start_matches(character);
    let length = line.len() - rest.len();
    if length < 3 || (character == '`' && rest.contains('`')) {
        return None;
    }
    Some((character, length, rest.trim().is_empty()))
}

fn chapter_title(line: &str, in_fence: bool, novel_title: &str) -> Option<String> {
    if line.is_empty() || line.chars().nth(MAX_HEADING_CHARACTERS).is_some() {
        return None;
    }
    let unmarked = line.trim_start_matches('#');
    let level = line.len() - unmarked.len();
    let is_markdown_heading = (1..=6).contains(&level) && unmarked.starts_with([' ', '\t']);
    if is_markdown_heading && in_fence {
        return None;
    }
    let content = if is_markdown_heading {
        let content = unmarked.trim();
        match content.rsplit_once(' ') {
            Some((content, closing)) if closing.chars().all(|character| character == '#') => {
                content.trim_end()
            }
            _ => content,
        }
    } else {
        line
    };
    let title = clean_title(content);
    if title.is_empty() || title == novel_title {
        return None;
    }
    let is_chapter = (is_markdown_heading && level <= 2)
        || is_numbered_chinese_chapter(&title)
        || is_special_chinese_chapter(&title)
        || is_english_chapter(&title);
    is_chapter.then_some(title)
}

fn is_chinese_numeral(character: char) -> bool {
    CHINESE_NUMERALS.contains(character)
}

fn is_title_separator(character: char) -> bool {
    character.is_whitespace() || TITLE_SEPARATORS.contains(character)
}

fn starts_title(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(is_title_separator)
}

fn is_numbered_chinese_chapter(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('第') else {
        return false;
    };
    let number = rest.trim_start();
    let after_number = number.trim_start_matches(is_chinese_numeral);
    if after_number.len() == number.len() {
        return false;
    }
    let mut characters = after_number.trim_start().chars();
    let unit = characters.next();
    let title = characters.as_str();
    match unit {
        Some('章') => starts_title(title) || !title.ends_with(PROSE_ENDINGS),
        Some('回' | '节' | '部' | '卷') => starts_title(title),
        _ => false,
    }
}

fn is_special_chinese_chapter(line: &str) -> bool {
    CHINESE_SPECIAL_CHAPTERS.iter().any(|word| {
        line.strip_prefix(*word).is_some_and(|rest| {
            starts_title(rest)
                || (*word == "番外"
                    && rest.starts_with(|character: char| {
                        character == '篇' || is_chinese_numeral(character)
                    }))
        })
    })
}

fn is_english_chapter(line: &str) -> bool {
    let lowercase = line.to_ascii_lowercase();
    if ["prologue", "epilogue"].iter().any(|word| {
        lowercase
            .strip_prefix(*word)
            .is_some_and(|rest| starts_title(rest.trim_start()))
    }) {
        return true;
    }
    let Some(rest) = lowercase.strip_prefix("chapter ") else {
        return false;
    };
    let rest = rest.trim_start();
    let number_end = rest
        .find(|character: char| !character.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    let (number, title) = rest.split_at(number_end);
    let starts_lowercase = line
        .get(line.len() - title.len()..)
        .is_some_and(|title| title.trim_start().starts_with(char::is_lowercase));
    let reads_as_prose = !starts_title(title.trim_start())
        && (starts_lowercase || title.ends_with(PROSE_ENDINGS));
    is_english_number(number) && starts_title(title) && !reads_as_prose
}

fn is_english_number(word: &str) -> bool {
    !word.is_empty()
        && (word.chars().all(|character| character.is_ascii_digit())
            || word.chars().all(|character| "ivxlcdm".contains(character))
            || ENGLISH_NUMBER_WORDS.contains(&word))
}

fn is_hard_wrapped(lines: &[&str], headings: &[Option<String>]) -> bool {
    let is_prose = |index: usize| {
        lines.get(index).is_some_and(|line| !line.trim().is_empty())
            && headings.get(index).is_some_and(Option::is_none)
    };
    let mut joined = 0;
    let mut unfinished = 0;
    for (index, line) in lines.iter().enumerate() {
        if !is_prose(index) || !is_prose(index + 1) {
            continue;
        }
        joined += 1;
        if !line.trim_end().ends_with(is_sentence_ending) {
            unfinished += 1;
        }
    }
    unfinished * 2 > joined
}

fn is_sentence_ending(character: char) -> bool {
    SENTENCE_ENDINGS.contains(character)
}

fn split_segments(lines: &[&str], headings: Vec<Option<String>>) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut open = Segment {
        title: None,
        heading: None,
        start: 0,
        end: lines.len(),
    };
    for (index, title) in headings.into_iter().enumerate() {
        if title.is_none() {
            continue;
        }
        let body_start = open.heading.map_or(open.start, |heading| heading + 1);
        let has_body = lines
            .get(body_start..index)
            .is_some_and(|body| body.iter().any(|line| !line.trim().is_empty()));
        if has_body {
            open.end = index;
            segments.push(open);
            open = Segment {
                title,
                heading: Some(index),
                start: index,
                end: lines.len(),
            };
        } else {
            open.title = title;
            open.heading = Some(index);
        }
    }
    segments.push(open);
    segments
}

fn collect_paragraphs(
    lines: &[&str],
    segment: &Segment,
    hard_wrapped: bool,
    byte_limit: usize,
) -> Vec<Paragraph> {
    let mut paragraphs = Vec::<Paragraph>::new();
    let mut follows_text = false;
    for (index, line) in lines
        .iter()
        .enumerate()
        .take(segment.end)
        .skip(segment.start)
    {
        if line.trim().is_empty() || segment.heading == Some(index) {
            follows_text = false;
            continue;
        }
        let line_number = index + 1;
        let continues = follows_text && hard_wrapped && !line.starts_with(char::is_whitespace);
        for piece in split_long_line(line, byte_limit / 2) {
            let markdown = escape_line(piece);
            match paragraphs.last_mut() {
                Some(paragraph)
                    if continues
                        && paragraph.markdown.len() + 1 + markdown.len() <= byte_limit =>
                {
                    paragraph.markdown.push('\n');
                    paragraph.markdown.push_str(&markdown);
                    paragraph.end_line = line_number;
                    paragraph.character_count += count_characters(piece);
                }
                _ => paragraphs.push(Paragraph {
                    start_line: line_number,
                    end_line: line_number,
                    character_count: count_characters(piece),
                    markdown,
                }),
            }
        }
        follows_text = true;
    }
    paragraphs
}

fn split_long_line(line: &str, byte_limit: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = line.trim_matches([' ', '\t']);
    while rest.len() > byte_limit {
        let boundary = (1..=byte_limit)
            .rev()
            .find(|index| rest.is_char_boundary(*index))
            .unwrap_or(rest.len());
        let (window, _) = rest.split_at(boundary);
        let cut = window
            .char_indices()
            .rev()
            .find(|(_, character)| is_sentence_ending(*character))
            .map_or(boundary, |(index, character)| index + character.len_utf8());
        let (piece, remainder) = rest.split_at(cut);
        pieces.push(piece.trim_end_matches([' ', '\t']));
        rest = remainder.trim_start_matches([' ', '\t']);
    }
    if !rest.is_empty() {
        pieces.push(rest);
    }
    pieces
}

fn escape_line(line: &str) -> String {
    let mut escaped = String::with_capacity(line.len() + 1);
    if line.starts_with("```")
        || line.starts_with("~~~")
        || line.starts_with('<')
        || line.chars().all(|character| character == '=')
        || line.chars().all(|character| character == '-')
    {
        escaped.push('\\');
    }
    let mut previous = None;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        let next = characters.peek().copied();
        let opens_syntax = match character {
            '#' => matches!(previous, None | Some(' ' | '\t' | '>')),
            '@' => next == Some('{') && previous != Some('\\'),
            '{' => next == Some('#') && previous != Some('\\'),
            _ => false,
        };
        if opens_syntax {
            escaped.push('\\');
        }
        escaped.push(character);
        previous = Some(character);
    }
    escaped
}

fn chunk_paragraphs(
    paragraphs: Vec<Paragraph>,
    paragraphs_per_section: usize,
    byte_limit: usize,
) -> Vec<Vec<Paragraph>> {
    let mut chunks = Vec::new();
    let mut open = Vec::new();
    let mut used = 0;
    for paragraph in paragraphs {
        let content = paragraph.markdown.len() + PARAGRAPH_SEPARATOR_BYTES;
        let cost = if open.len().is_multiple_of(paragraphs_per_section) {
            content + SECTION_HEADING_BYTES
        } else {
            content
        };
        if !open.is_empty() && used + cost > byte_limit {
            chunks.push(mem::take(&mut open));
            used = content + SECTION_HEADING_BYTES;
        } else {
            used += cost;
        }
        open.push(paragraph);
    }
    chunks.push(open);
    chunks
}

fn yaml_text(text: String) -> String {
    Value::String(text).to_string()
}

impl ChapterSource<'_> {
    fn documents(
        &self,
        paragraphs: Vec<Paragraph>,
        paragraphs_per_section: usize,
        byte_limit: usize,
    ) -> Vec<ImportedSourceChapter> {
        let chunks = chunk_paragraphs(paragraphs, paragraphs_per_section, byte_limit);
        let part_count = chunks.len();
        let mut next_paragraph = 1;
        let mut documents = Vec::with_capacity(part_count);
        for (index, chunk) in chunks.iter().enumerate() {
            let part_number = (part_count > 1).then_some(index + 1);
            documents.push(self.document(
                chunk,
                part_number.map(|part| (part, part_count)),
                next_paragraph,
                paragraphs_per_section,
            ));
            next_paragraph += chunk.len();
        }
        documents
    }

    fn document(
        &self,
        paragraphs: &[Paragraph],
        part: Option<(usize, usize)>,
        first_paragraph: usize,
        paragraphs_per_section: usize,
    ) -> ImportedSourceChapter {
        let opens_chapter = part.is_none_or(|(number, _)| number == 1);
        let heading_line = self.heading_line.filter(|_| opens_chapter);
        let source_start_line = heading_line
            .into_iter()
            .chain(paragraphs.first().map(|paragraph| paragraph.start_line))
            .min()
            .unwrap_or(1);
        let source_end_line = heading_line
            .into_iter()
            .chain(paragraphs.last().map(|paragraph| paragraph.end_line))
            .max()
            .unwrap_or(source_start_line);
        let heading_characters = if opens_chapter {
            self.heading_characters
        } else {
            0
        };
        let mut doc_id = format!("{}-ch{:03}", self.slug, self.number);
        let mut title = self.title.clone();
        if let Some((number, count)) = part {
            doc_id.push_str(&format!("-p{number}"));
            title.push_str(&format!(" ({number}/{count})"));
        }
        let mut markdown = format!(
            "---\nid: {doc_id}\nkind: source\nname: {}\nsummary: {}\n---\n\nSource lines: {source_start_line}–{source_end_line}\n\n# {}\n",
            yaml_text(title.clone()),
            yaml_text(format!(
                "{}, source lines {source_start_line}–{source_end_line}",
                self.novel_title
            )),
            escape_line(&title),
        );
        let mut anchor_ids = Vec::new();
        let mut section_start = first_paragraph;
        for section in paragraphs.chunks(paragraphs_per_section) {
            let section_end = section_start + section.len() - 1;
            let anchor = format!("p{section_start:02}");
            let span = if section_start == section_end {
                section_start.to_string()
            } else {
                format!("{section_start}–{section_end}")
            };
            markdown.push_str(&format!(
                "\n### {} {span} {{#{anchor}}}\n",
                self.paragraph_label
            ));
            for paragraph in section {
                markdown.push('\n');
                markdown.push_str(&paragraph.markdown);
                markdown.push('\n');
            }
            anchor_ids.push(anchor);
            section_start = section_end + 1;
        }
        ImportedSourceChapter {
            chapter_number: self.number,
            part_number: part.map(|(number, _)| number),
            relative_path: format!("{SOURCE_DIRECTORY}/{doc_id}.md"),
            doc_id,
            title,
            source_start_line,
            source_end_line,
            character_count: heading_characters
                + paragraphs
                    .iter()
                    .map(|paragraph| paragraph.character_count)
                    .sum::<usize>(),
            anchor_ids,
            markdown,
        }
    }
}

fn render_index(
    title: &str,
    index_doc_id: &str,
    chapters: &[ImportedSourceChapter],
    total_source_lines: usize,
    is_chinese: bool,
) -> String {
    let name = if is_chinese {
        format!("{title} 原文索引")
    } else {
        format!("{title} source index")
    };
    let mut markdown = format!(
        "---\nid: {index_doc_id}\nkind: notes\nname: {}\nsummary: {}\n---\n\n# {}\n\nSource lines: 1–{total_source_lines}. Change Coverage from `unread` to `read` once a chapter has been read in full.\n\n## Coverage {{#coverage}}\n\n| Document | Title | Source lines | Characters | Coverage |\n| --- | --- | --- | --- | --- |\n",
        yaml_text(name.clone()),
        yaml_text(format!("{title}, {} source documents", chapters.len())),
        escape_line(&name),
    );
    for chapter in chapters {
        markdown.push_str(&format!(
            "| @{{{}}} | {} | {}–{} | {} | unread |\n",
            chapter.doc_id,
            escape_line(&chapter.title).replace('|', "\\|"),
            chapter.source_start_line,
            chapter.source_end_line,
            chapter.character_count,
        ));
    }
    markdown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::{parse_source, resolve, update_snapshot};
    use crate::contracts::{
        MarkdownAnchor, MarkdownField, MarkdownFrontMatter, MarkdownHeading, MarkdownSourceView,
        SemanticUpdate, SourceFile, Target,
    };
    use std::sync::Arc;

    fn split(title: &str, text: &str) -> NovelSourceImportPlan {
        split_novel_to_source_documents(title, None, text, &SourceImportOptions::default())
            .expect("import plan")
    }

    fn document_view(markdown: &str) -> MarkdownSourceView {
        let field = |name: &str| {
            let marker = format!("\n{name}: ");
            let start = markdown.find(&marker).expect("field") + marker.len();
            let length = markdown[start..].find('\n').expect("line end");
            let raw = &markdown[start..start + length];
            let value = serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned());
            MarkdownField::new(value, start..start + length)
        };
        let body = markdown.find("\n---\n\n").expect("front matter end") + 6;
        let mut headings = Vec::new();
        let mut offset = 0;
        for line in markdown.split_inclusive('\n') {
            let content = line.trim_end();
            let depth = content.len() - content.trim_start_matches('#').len();
            if depth > 0 {
                let end = offset + content.len();
                let anchor = content.rfind(" {#").map(|start| {
                    let start = offset + start + 1;
                    MarkdownAnchor::new(&markdown[start + 2..end - 1], start..end, start + 2..end - 1)
                });
                let text_end = anchor.as_ref().map_or(end, |anchor| anchor.range().start - 1);
                headings.push(MarkdownHeading::new(
                    u8::try_from(depth).expect("depth"),
                    offset..end,
                    offset + depth + 1..text_end,
                    offset..markdown.len(),
                    anchor,
                ));
            }
            offset += line.len();
        }
        let scannable = body..markdown.len();
        MarkdownSourceView::new("rev-1")
            .with_front_matter(
                MarkdownFrontMatter::new()
                    .with_id(field("id"))
                    .with_kind(field("kind"))
                    .with_name(field("name"))
                    .with_summary(field("summary")),
            )
            .with_headings(headings)
            .with_scannable_ranges(std::iter::once(scannable).collect())
    }

    fn assert_compiles(plan: &NovelSourceImportPlan) {
        let mut files = vec![(plan.index_path.as_str(), plan.index_markdown.as_str())];
        files.extend(
            plan.chapters
                .iter()
                .map(|chapter| (chapter.relative_path.as_str(), chapter.markdown.as_str())),
        );
        let mut update = SemanticUpdate::new();
        for (path, markdown) in &files {
            let delta = parse_source(
                SourceFile::new(
                    (*path).to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(markdown.as_bytes()),
                ),
                Some(document_view(markdown)),
            );
            assert!(delta.is_valid(), "{path}: {:?}", delta.diagnostics());
            assert!(
                delta.diagnostics().is_empty(),
                "{path}: {:?}",
                delta.diagnostics()
            );
            update = update.with_file(delta);
        }
        let snapshot = update_snapshot(None, update);
        for (path, _) in &files {
            let diagnostics = snapshot.diagnostics(path);
            assert!(diagnostics.is_empty(), "{path}: {diagnostics:?}");
        }
        for chapter in &plan.chapters {
            assert!(
                plan.index_markdown
                    .contains(&format!("| @{{{}}} |", chapter.doc_id))
            );
            for anchor in &chapter.anchor_ids {
                let target = Target::parse(&format!("@{{{}/{anchor}}}", chapter.doc_id))
                    .expect("anchor target");
                assert!(resolve(&snapshot, &target).is_ok(), "{target:?}");
            }
        }
    }

    fn ranges(plan: &NovelSourceImportPlan) -> Vec<(&str, &str, usize, usize)> {
        plan.chapters
            .iter()
            .map(|chapter| {
                (
                    chapter.doc_id.as_str(),
                    chapter.title.as_str(),
                    chapter.source_start_line,
                    chapter.source_end_line,
                )
            })
            .collect()
    }

    #[test]
    fn chinese_chapters_keep_line_ranges_and_group_paragraphs_under_anchors() {
        let text = "雨夜\r\n作者：某人\r\n\r\n楔子\r\n　　船沉了。\r\n第一卷 风起\r\n\r\n第一章 客栈\r\n一。\r\n二。\r\n三。\r\n第三回合他输了。\r\n五。\r\n六。\r\n七。\r\n\r\n第2章夜谈\r\n“谁？”\r\n番外一\r\n尾声响起。\r\n";
        let plan = split("雨夜", text);
        assert_eq!(plan.slug, "yuye");
        assert_eq!(
            ranges(&plan),
            [
                ("yuye-ch000", "正文之前", 1, 2),
                ("yuye-ch001", "楔子", 4, 5),
                ("yuye-ch002", "第一章 客栈", 6, 15),
                ("yuye-ch003", "第2章夜谈", 17, 18),
                ("yuye-ch004", "番外一", 19, 20),
            ]
        );
        assert_eq!(plan.total_source_lines, 20);
        assert_eq!(plan.total_characters, count_characters(text));
        let chapter = &plan.chapters[2];
        assert_eq!(chapter.anchor_ids, ["p01", "p07"]);
        assert_eq!(chapter.relative_path, "docs/source/yuye-ch002.md");
        assert!(chapter.markdown.contains("\n---\n\nSource lines: 6–15\n"));
        assert!(chapter.markdown.contains("\n### 段落 1–6 {#p01}\n\n第一卷 风起\n"));
        assert!(plan.index_markdown.contains(
            "| @{yuye-ch002} | 第一章 客栈 | 6–15 |"
        ));
        assert_eq!(plan.index_markdown.matches("| unread |").count(), 5);
        assert_compiles(&plan);
    }

    #[test]
    fn english_chapters_join_wrapped_lines_and_ignore_prose_and_fenced_headings() {
        let text = "PROLOGUE\n\nThe rain had not stopped\nfor nine days.\n\nChapter 3 was the one she\nnever finished reading.\n\nChapter I. The Inn.\n\nShe knocked twice\nand waited.\n\n```\n# not a chapter\n```\n\nchapter twenty-one: Ash\n\nNobody answered\nthe door.\n\n## Afterword ##\n\nThe end came\nquietly.\n";
        let plan = split("Nine Days of Rain", text);
        assert_eq!(
            ranges(&plan),
            [
                ("nine-days-of-rain-ch001", "PROLOGUE", 1, 7),
                ("nine-days-of-rain-ch002", "Chapter I. The Inn.", 9, 16),
                ("nine-days-of-rain-ch003", "chapter twenty-one: Ash", 18, 21),
                ("nine-days-of-rain-ch004", "Afterword", 23, 26),
            ]
        );
        assert!(plan.chapters[0].markdown.contains(
            "\n### Paragraph 1–2 {#p01}\n\nThe rain had not stopped\nfor nine days.\n\n"
        ));
        assert!(plan.chapters[1].markdown.contains("\\```\n\\# not a chapter\n\\```\n"));
        assert_compiles(&plan);
    }

    #[test]
    fn text_without_headings_splits_into_bounded_parts_at_paragraphs() {
        let options = SourceImportOptions {
            max_chapter_bytes: 16 * 1024,
            ..SourceImportOptions::default()
        };
        let paragraph = "他没有回头，雨一直下。".repeat(20);
        let unbroken = "雨".repeat(20_000);
        let text = format!("{}{unbroken}\n", format!("{paragraph}\n\n").repeat(100));
        let plan = split_novel_to_source_documents("Rain", Some("rain"), &text, &options)
            .expect("import plan");
        assert!(plan.chapters.len() > 5);
        for (index, chapter) in plan.chapters.iter().enumerate() {
            assert_eq!(chapter.chapter_number, 1);
            assert_eq!(chapter.part_number, Some(index + 1));
            assert_eq!(chapter.doc_id, format!("rain-ch001-p{}", index + 1));
            assert!(chapter.markdown.len() <= options.max_chapter_bytes);
        }
        assert_eq!(plan.chapters[0].source_start_line, 1);
        for pair in plan.chapters.windows(2) {
            assert!(pair[0].source_end_line <= pair[1].source_start_line);
        }
        let anchors = plan
            .chapters
            .iter()
            .flat_map(|chapter| &chapter.anchor_ids)
            .collect::<Vec<_>>();
        assert_eq!(anchors.iter().collect::<BTreeSet<_>>().len(), anchors.len());
        assert_eq!(
            plan.chapters.last().map(|chapter| chapter.source_end_line),
            Some(201)
        );
        assert_eq!(plan.total_characters, count_characters(&text));
        assert_compiles(&plan);
    }

    #[test]
    fn markup_in_the_novel_cannot_break_generated_documents() {
        let text = "第一章 \"引号\" | @{hero} {#p01}\n@{ghost/s01} 说。\n# 标题 {#p01}\n> ## 引文 {#p01}\n<!-- 未闭合\n```\n---\n===\n最后一句。\n";
        let plan = split("A \"quoted\" \\ title", text);
        assert_eq!(plan.chapters.len(), 2);
        assert!(plan.chapters[0].markdown.contains("\n\\@{ghost/s01} 说。\n"));
        assert!(plan.chapters[1].markdown.contains("\n> \\## 引文 \\{#p01}\n"));
        assert!(plan.chapters[1].markdown.contains("\n\\<!-- 未闭合\n"));
        assert_compiles(&plan);
    }

    #[test]
    fn invalid_requests_are_refused() {
        let options = SourceImportOptions::default();
        let error = |title: &str, slug: Option<&str>, text: &str| {
            split_novel_to_source_documents(title, slug, text, &options).expect_err("refused")
        };
        assert_eq!(error(" ", None, "text"), SourceImportError::InvalidTitle);
        assert_eq!(error("Rain", None, "\n \n"), SourceImportError::EmptyText);
        for slug in ["Rain", "../rain", "雨"] {
            assert_eq!(
                error("Rain", Some(slug), "text"),
                SourceImportError::InvalidSlug {
                    slug: slug.to_owned()
                }
            );
        }
        let chapters = (1..=6_000)
            .map(|number| format!("Chapter {number}\n\nText.\n\n"))
            .collect::<String>();
        assert_eq!(
            error("Rain", None, &chapters),
            SourceImportError::TooManyChapters { documents: 6_000 }
        );
    }
}
