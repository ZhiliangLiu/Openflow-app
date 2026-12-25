use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::layout::{ProjectionPurpose, SemanticNodeRole};

const ZONE_GUTTER: f64 = 160.0;
const ROW_GAP: f64 = 96.0;
const GROUP_GAP: f64 = 192.0;
const STACK_GAP: f64 = 32.0;
const COLUMN_GAP: f64 = 96.0;
const ROW_STACK_LIMIT: usize = 6;
const COLUMN_CARD_LIMIT: usize = 8;
const COLUMN_ROW_DRIFT: usize = 3;
const UNCONNECTED_MIN_WIDTH: f64 = 1600.0;

pub(crate) struct ZoneCard<'a> {
    pub(crate) role: SemanticNodeRole,
    pub(crate) title: &'a str,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

pub(crate) struct ZoneLink {
    pub(crate) source: usize,
    pub(crate) target: usize,
    pub(crate) purpose: ProjectionPurpose,
}

#[derive(Clone, Copy, Debug)]
pub struct RowCard {
    row: usize,
    top: f64,
    height: f64,
}

impl RowCard {
    pub fn new(row: usize, top: f64, height: f64) -> Self {
        Self { row, top, height }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Zone {
    Reference,
    Image { shared: bool },
    Video,
    Audio,
    Unconnected,
}

type Column = Vec<(usize, f64)>;

pub fn natural_compare(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left, right);
    loop {
        let left_digits = leading_digits(left);
        let right_digits = leading_digits(right);
        if !left_digits.is_empty() && !right_digits.is_empty() {
            let left_number = left_digits.trim_start_matches('0');
            let right_number = right_digits.trim_start_matches('0');
            let ordering = left_number
                .len()
                .cmp(&right_number.len())
                .then_with(|| left_number.cmp(right_number));
            if ordering.is_ne() {
                return ordering;
            }
            left = &left[left_digits.len()..];
            right = &right[right_digits.len()..];
            continue;
        }
        let mut left_characters = left.chars();
        let mut right_characters = right.chars();
        match (left_characters.next(), right_characters.next()) {
            (Some(left_character), Some(right_character)) if left_character == right_character => {
                left = left_characters.as_str();
                right = right_characters.as_str();
            }
            (left_character, right_character) => return left_character.cmp(&right_character),
        }
    }
}

fn leading_digits(text: &str) -> &str {
    let rest = text.trim_start_matches(|character: char| character.is_ascii_digit());
    &text[..text.len() - rest.len()]
}

pub fn stack_in_columns(cards: &[RowCard], gap: f64) -> Vec<Vec<(usize, f64)>> {
    let mut columns: Vec<Column> = Vec::new();
    let mut free_top = 0.0;
    let mut lowest_row = 0;
    for (index, card) in cards.iter().enumerate() {
        let top = match columns.last_mut() {
            Some(column)
                if column.len() < COLUMN_CARD_LIMIT
                    && card.row + COLUMN_ROW_DRIFT >= lowest_row =>
            {
                let top = card.top.max(free_top);
                column.push((index, top));
                lowest_row = lowest_row.max(card.row);
                top
            }
            _ => {
                columns.push(vec![(index, card.top)]);
                lowest_row = card.row;
                card.top
            }
        };
        free_top = top + card.height + gap;
    }
    columns
}

pub(crate) fn place_in_zones(
    cards: &[ZoneCard<'_>],
    links: &[ZoneLink],
    reference_users: &[Vec<usize>],
    film: &[usize],
) -> Vec<(f64, f64)> {
    let count = cards.len();
    let mut targets = vec![BTreeSet::new(); count];
    let mut sources = vec![BTreeSet::new(); count];
    let mut link_ranks = vec![u8::MAX; count];
    for link in links.iter().filter(|link| link.source != link.target) {
        targets[link.source].insert(link.target);
        sources[link.target].insert(link.source);
        link_ranks[link.source] = link_ranks[link.source].min(link_rank(link.purpose));
    }
    let mut by_title: Vec<usize> = (0..count).collect();
    by_title.sort_by(|left, right| {
        natural_compare(cards[*left].title, cards[*right].title).then(left.cmp(right))
    });

    let mut video_rows = vec![None; count];
    for (row, &video) in film.iter().enumerate() {
        video_rows[video] = Some(row);
    }
    let has_direct_link = |card: usize| !targets[card].is_empty() || !sources[card].is_empty();
    let mut rows_by_reference: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for users in reference_users {
        let mut shot_rows = BTreeSet::new();
        for &user in users {
            match video_rows[user] {
                Some(row) => {
                    shot_rows.insert(row);
                }
                None => shot_rows.extend(reached_rows(user, &targets, &video_rows, |_| true)),
            }
        }
        let linked_only_here =
            |user: &&usize| video_rows[**user].is_none() && !has_direct_link(**user);
        for &user in users.iter().filter(linked_only_here) {
            rows_by_reference
                .entry(user)
                .or_default()
                .extend(shot_rows.iter().copied());
        }
    }
    let mut zones: Vec<Zone> = (0..count)
        .map(|card| {
            let linked = has_direct_link(card) || rows_by_reference.contains_key(&card);
            zone_for(cards[card].role, linked)
        })
        .collect();
    let mut rows = video_rows.clone();
    let mut first_free_row = film.len();
    for card in 0..count {
        if matches!(zones[card], Zone::Video | Zone::Unconnected) {
            continue;
        }
        if let Some(shot_rows) = rows_by_reference.get(&card) {
            rows[card] = median_row(shot_rows).or(Some(film.len()));
            if shot_rows.is_empty() {
                first_free_row = film.len() + 1;
            } else if let Zone::Image { shared } = &mut zones[card] {
                *shared = true;
            }
            continue;
        }
        let mut users = reached_rows(card, &targets, &video_rows, |_| true);
        if let Zone::Image { shared } = &mut zones[card] {
            *shared = users.len() > 1;
        }
        if users.is_empty() {
            users = reached_rows(card, &sources, &video_rows, |_| true);
        }
        rows[card] = median_row(&users);
    }
    let row_count = fill_missing_rows(
        &mut rows,
        &zones,
        &targets,
        &sources,
        &by_title,
        first_free_row,
    );

    let depths = image_depths(&zones, &targets);
    let mut row_stacks: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut shared_images: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    let mut references = Vec::new();
    let mut audio = Vec::new();
    let mut unconnected = Vec::new();
    for &card in &by_title {
        let Some(row) = rows[card] else {
            unconnected.push(card);
            continue;
        };
        match zones[card] {
            Zone::Reference => references.push((row, card)),
            Zone::Image { shared: true } => {
                shared_images.entry(depths[card]).or_default().push((row, card));
            }
            Zone::Image { shared: false } => {
                row_stacks.entry((depths[card], row)).or_default().push(card);
            }
            Zone::Audio => audio.push((row, card)),
            Zone::Video => {}
            Zone::Unconnected => unconnected.push(card),
        }
    }
    let mut row_heights = vec![0.0_f64; row_count];
    for (row, &video) in film.iter().enumerate() {
        row_heights[row] = cards[video].height;
    }
    for (&(_, row), stack) in &mut row_stacks {
        stack.sort_by_key(|card| link_ranks[*card]);
        for column in stack.chunks(ROW_STACK_LIMIT) {
            let height = column.iter().map(|card| cards[*card].height).sum::<f64>()
                + STACK_GAP * column.len().saturating_sub(1) as f64;
            row_heights[row] = row_heights[row].max(height);
        }
    }
    let row_tops = row_tops(&row_heights, &video_groups(film, &targets, &video_rows, &zones));

    let mut positions = vec![(0.0, 0.0); count];
    let mut placed = Vec::with_capacity(count);
    let mut video_width = None;
    for (row, &video) in film.iter().enumerate() {
        positions[video] = (0.0, row_tops[row]);
        placed.push(video);
        video_width = Some(cards[video].width.max(video_width.unwrap_or(0.0)));
    }

    let in_columns = |lane: &[(usize, usize)]| -> Vec<Column> {
        let row_cards: Vec<RowCard> = lane
            .iter()
            .map(|&(row, card)| RowCard::new(row, row_tops[row], cards[card].height))
            .collect();
        stack_in_columns(&row_cards, ROW_GAP)
            .into_iter()
            .map(|column| {
                column
                    .into_iter()
                    .map(|(index, top)| (lane[index].1, top))
                    .collect()
            })
            .collect()
    };
    let mut image_columns: Vec<Column> = Vec::new();
    for lane in shared_images.values_mut().rev() {
        lane.sort_by_key(|(row, _)| *row);
        image_columns.extend(in_columns(lane.as_slice()));
    }
    let mut row_columns: BTreeMap<(usize, usize), Column> = BTreeMap::new();
    for ((depth, row), stack) in row_stacks {
        for (wrap, wrapped) in stack.chunks(ROW_STACK_LIMIT).enumerate() {
            let column = row_columns.entry((depth, wrap)).or_default();
            let mut top = row_tops[row];
            for &card in wrapped {
                column.push((card, top));
                top += cards[card].height + STACK_GAP;
            }
        }
    }
    image_columns.extend(row_columns.into_values().rev());
    references.sort_by_key(|(row, card)| (cards[*card].role, *row));
    let reference_columns = in_columns(references.as_slice());
    let mut left_edge = 0.0;
    for zone in [image_columns, reference_columns] {
        let mut right = left_edge - ZONE_GUTTER;
        for column in zone.into_iter().rev() {
            let width = column
                .iter()
                .map(|(card, _)| cards[*card].width)
                .fold(0.0, f64::max);
            for (card, top) in column {
                positions[card] = (right - cards[card].width, top);
                placed.push(card);
            }
            left_edge = right - width;
            right = left_edge - COLUMN_GAP;
        }
    }

    audio.sort_by_key(|(row, _)| *row);
    let audio_left = video_width.map_or(0.0, |width| width + ZONE_GUTTER);
    let mut free_top = 0.0_f64;
    for (row, card) in audio {
        let top = row_tops[row].max(free_top);
        positions[card] = (audio_left, top);
        placed.push(card);
        free_top = top + cards[card].height + STACK_GAP;
    }

    let left = placed
        .iter()
        .map(|card| positions[*card].0)
        .reduce(f64::min)
        .unwrap_or(0.0);
    let right = placed
        .iter()
        .map(|card| positions[*card].0 + cards[*card].width)
        .fold(left, f64::max);
    let top = placed
        .iter()
        .map(|card| positions[*card].1 + cards[*card].height + GROUP_GAP)
        .fold(0.0, f64::max);
    unconnected.sort_by_key(|card| cards[*card].role);
    place_unconnected(
        cards,
        &unconnected,
        (left, top),
        (right - left).max(UNCONNECTED_MIN_WIDTH),
        &mut positions,
    );
    positions
}

fn link_rank(purpose: ProjectionPurpose) -> u8 {
    match purpose {
        ProjectionPurpose::FirstFrame => 0,
        ProjectionPurpose::LastFrame => 1,
        ProjectionPurpose::StructuralInput => 2,
        ProjectionPurpose::Prompt => 3,
        ProjectionPurpose::Sequence => 4,
    }
}

fn zone_for(role: SemanticNodeRole, linked: bool) -> Zone {
    match role {
        SemanticNodeRole::GenerationVideo => Zone::Video,
        _ if !linked => Zone::Unconnected,
        SemanticNodeRole::GenerationImage | SemanticNodeRole::Media => {
            Zone::Image { shared: false }
        }
        SemanticNodeRole::GenerationAudio | SemanticNodeRole::MediaAudio => Zone::Audio,
        SemanticNodeRole::Character
        | SemanticNodeRole::Location
        | SemanticNodeRole::Prop
        | SemanticNodeRole::Style
        | SemanticNodeRole::Voice
        | SemanticNodeRole::EntityOther
        | SemanticNodeRole::Document
        | SemanticNodeRole::Note
        | SemanticNodeRole::Other => Zone::Reference,
    }
}

fn median_row(rows: &BTreeSet<usize>) -> Option<usize> {
    rows.iter().nth(rows.len().saturating_sub(1) / 2).copied()
}

fn reached_rows(
    start: usize,
    neighbors: &[BTreeSet<usize>],
    video_rows: &[Option<usize>],
    passes: impl Fn(usize) -> bool,
) -> BTreeSet<usize> {
    let mut reached = BTreeSet::new();
    let mut visited = BTreeSet::from([start]);
    let mut waiting = vec![start];
    while let Some(card) = waiting.pop() {
        for &neighbor in &neighbors[card] {
            if let Some(row) = video_rows[neighbor] {
                reached.insert(row);
            } else if passes(neighbor) && visited.insert(neighbor) {
                waiting.push(neighbor);
            }
        }
    }
    reached
}

fn fill_missing_rows(
    rows: &mut [Option<usize>],
    zones: &[Zone],
    targets: &[BTreeSet<usize>],
    sources: &[BTreeSet<usize>],
    by_title: &[usize],
    first_free_row: usize,
) -> usize {
    loop {
        let settled: Vec<(usize, usize)> = (0..rows.len())
            .filter(|card| rows[*card].is_none())
            .filter_map(|card| {
                let nearest = targets[card]
                    .iter()
                    .chain(&sources[card])
                    .filter_map(|neighbor| rows[*neighbor])
                    .min()?;
                Some((card, nearest))
            })
            .collect();
        if settled.is_empty() {
            break;
        }
        for (card, row) in settled {
            rows[card] = Some(row);
        }
    }
    let mut row_count = first_free_row;
    for &start in by_title {
        if rows[start].is_some() || zones[start] == Zone::Unconnected {
            continue;
        }
        rows[start] = Some(row_count);
        let mut waiting = vec![start];
        while let Some(card) = waiting.pop() {
            for &neighbor in targets[card].iter().chain(&sources[card]) {
                if rows[neighbor].is_none() {
                    rows[neighbor] = Some(row_count);
                    waiting.push(neighbor);
                }
            }
        }
        row_count += 1;
    }
    row_count
}

fn image_depths(zones: &[Zone], targets: &[BTreeSet<usize>]) -> Vec<usize> {
    let mut depths = vec![0; zones.len()];
    let mut remaining: BTreeSet<usize> = (0..zones.len())
        .filter(|card| matches!(zones[*card], Zone::Image { .. }))
        .collect();
    while let Some(&first) = remaining.first() {
        let card = remaining
            .iter()
            .copied()
            .find(|card| {
                !targets[*card]
                    .iter()
                    .any(|target| zones[*target] == zones[*card] && remaining.contains(target))
            })
            .unwrap_or(first);
        remaining.remove(&card);
        depths[card] = targets[card]
            .iter()
            .filter(|target| zones[**target] == zones[card] && !remaining.contains(*target))
            .map(|target| depths[*target] + 1)
            .max()
            .unwrap_or(0);
    }
    depths
}

fn video_groups(
    film: &[usize],
    targets: &[BTreeSet<usize>],
    video_rows: &[Option<usize>],
    zones: &[Zone],
) -> Vec<usize> {
    let mut groups: Vec<usize> = (0..film.len()).collect();
    for (row, &video) in film.iter().enumerate() {
        let linked = reached_rows(video, targets, video_rows, |card| {
            matches!(zones[card], Zone::Image { .. })
        });
        for other in linked {
            let (kept, merged) = (groups[row], groups[other]);
            for group in &mut groups {
                if *group == merged {
                    *group = kept;
                }
            }
        }
    }
    groups
}

fn row_tops(row_heights: &[f64], groups: &[usize]) -> Vec<f64> {
    let mut tops = Vec::with_capacity(row_heights.len());
    let mut top = 0.0;
    for (row, height) in row_heights.iter().enumerate() {
        tops.push(top);
        let gap = match (groups.get(row), groups.get(row + 1)) {
            (Some(group), Some(next)) if group == next => ROW_GAP,
            _ => GROUP_GAP,
        };
        top += height + gap;
    }
    tops
}

fn place_unconnected(
    cards: &[ZoneCard<'_>],
    ordered: &[usize],
    origin: (f64, f64),
    width_limit: f64,
    positions: &mut [(f64, f64)],
) {
    let (left, mut top) = origin;
    let mut next_left = left;
    let mut line_height = 0.0_f64;
    let mut previous_role = None;
    for &card in ordered {
        let ZoneCard {
            role,
            width,
            height,
            ..
        } = cards[card];
        let new_type = previous_role.is_some_and(|previous| previous != role);
        let line_is_full = next_left > left && next_left + width > left + width_limit;
        if new_type || line_is_full {
            top += line_height + ROW_GAP;
            next_left = left;
            line_height = 0.0;
        }
        positions[card] = (next_left, top);
        next_left += width + COLUMN_GAP;
        line_height = line_height.max(height);
        previous_role = Some(role);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_reads_digit_runs_as_numbers() {
        let mut titles = ["镜头10", "镜头2", "镜头", "shot 1b", "镜头2 特写", "shot 01a"];
        titles.sort_by(|left, right| natural_compare(left, right));
        assert_eq!(
            titles,
            ["shot 01a", "shot 1b", "镜头", "镜头2", "镜头2 特写", "镜头10"]
        );
        assert_eq!(natural_compare("镜头02", "镜头2"), Ordering::Equal);
    }

    #[test]
    fn a_column_splits_at_the_card_limit_and_when_a_card_would_drift_away() {
        let card = |row: usize| RowCard::new(row, row as f64 * 300.0, 200.0);
        let same_row = vec![card(0); COLUMN_CARD_LIMIT + 1];
        let columns = stack_in_columns(&same_row, 100.0);
        assert_eq!(columns.len(), 2);
        assert_eq!(columns[0][1], (1, 300.0));
        assert_eq!(columns[1], [(COLUMN_CARD_LIMIT, 0.0)]);

        assert_eq!(stack_in_columns(&[card(3), card(0)], 100.0).len(), 1);
        assert_eq!(stack_in_columns(&[card(4), card(0)], 100.0).len(), 2);
    }
}
