use std::collections::{BTreeMap, BTreeSet};

use crate::document::{Point, Size};

pub const DEFAULT_GENERATION_CARD_WIDTH: f64 = 280.0;

#[derive(Clone, Debug)]
pub struct FilmShot<Id> {
    id: Id,
    position: Point,
    width: f64,
}

impl<Id> FilmShot<Id> {
    pub fn new(id: Id, position: Point, size: Option<Size>) -> Self {
        Self {
            id,
            position,
            width: size
                .map(|size| f64::from(size.width() as f32))
                .filter(|width| width.is_finite() && *width > 0.0)
                .unwrap_or(DEFAULT_GENERATION_CARD_WIDTH),
        }
    }

    fn shares_column_with(&self, anchor: &Self) -> bool {
        let offset = self.position.x() - anchor.position.x();
        let overlap = (anchor.width - offset).min(self.width);
        overlap * 2.0 >= anchor.width.min(self.width)
    }
}

pub fn film_order<Id: Clone + Ord>(
    shots: Vec<FilmShot<Id>>,
    sequence: &[(Id, Id)],
) -> Vec<Id> {
    let positioned = order_by_position(shots);
    let index: BTreeMap<&Id, usize> = positioned
        .iter()
        .enumerate()
        .map(|(index, id)| (id, index))
        .collect();
    let links: Vec<(usize, usize)> = sequence
        .iter()
        .filter_map(|(source, target)| Some((*index.get(source)?, *index.get(target)?)))
        .collect();
    follow_sequence(positioned.len(), &links)
        .into_iter()
        .filter_map(|index| positioned.get(index).cloned())
        .collect()
}

fn order_by_position<Id: Ord>(mut shots: Vec<FilmShot<Id>>) -> Vec<Id> {
    shots.sort_by(|left, right| {
        left.position
            .x()
            .total_cmp(&right.position.x())
            .then_with(|| left.position.y().total_cmp(&right.position.y()))
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut columns: Vec<Vec<FilmShot<Id>>> = Vec::new();
    for shot in shots {
        match columns.last_mut() {
            Some(column)
                if column
                    .first()
                    .is_some_and(|anchor| shot.shares_column_with(anchor)) =>
            {
                column.push(shot);
            }
            _ => columns.push(vec![shot]),
        }
    }
    for column in &mut columns {
        column.sort_by(|left, right| {
            left.position
                .y()
                .total_cmp(&right.position.y())
                .then_with(|| left.position.x().total_cmp(&right.position.x()))
                .then_with(|| left.id.cmp(&right.id))
        });
    }
    columns.into_iter().flatten().map(|shot| shot.id).collect()
}

fn follow_sequence(count: usize, links: &[(usize, usize)]) -> Vec<usize> {
    let mut successors = vec![BTreeSet::new(); count];
    let mut waiting_for = vec![0_usize; count];
    for &(source, target) in links {
        if source != target && successors[source].insert(target) {
            waiting_for[target] += 1;
        }
    }
    let mut remaining: BTreeSet<usize> = (0..count).collect();
    let mut follow_rank = vec![usize::MAX; count];
    let mut ready: BTreeSet<(usize, usize)> = (0..count)
        .filter(|shot| waiting_for[*shot] == 0)
        .map(|shot| (usize::MAX, shot))
        .collect();
    let mut ordered = Vec::with_capacity(count);
    while let Some(&first) = remaining.first() {
        let chosen = ready.pop_first().map_or(first, |(_, shot)| shot);
        remaining.remove(&chosen);
        ordered.push(chosen);
        for &successor in &successors[chosen] {
            if !remaining.contains(&successor) {
                continue;
            }
            if follow_rank[successor] == usize::MAX {
                follow_rank[successor] = remaining.len();
            }
            waiting_for[successor] -= 1;
            if waiting_for[successor] == 0 {
                ready.insert((follow_rank[successor], successor));
            }
        }
    }
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(id: &'static str, x: f64, y: f64) -> FilmShot<&'static str> {
        FilmShot::new(id, Point::new(x, y).expect("point"), None)
    }

    #[test]
    fn a_horizontal_row_reads_left_to_right() {
        let shots = vec![
            shot("c", 800.0, 0.0),
            shot("a", 0.0, 40.0),
            shot("b", 400.0, -40.0),
        ];
        assert_eq!(film_order(shots, &[]), ["a", "b", "c"]);
    }

    #[test]
    fn a_nudged_card_keeps_its_place_in_the_column() {
        let shots = vec![
            shot("a", 1.0, 0.0),
            shot("b", 0.0, 300.0),
            shot("c", -139.0, 600.0),
        ];
        assert_eq!(film_order(shots, &[]), ["a", "b", "c"]);
    }

    #[test]
    fn a_grid_reads_each_column_before_the_next() {
        let shots = vec![
            shot("a", 0.0, 0.0),
            shot("c", 400.0, 0.0),
            shot("b", 8.0, 300.0),
            shot("d", 392.0, 300.0),
        ];
        assert_eq!(film_order(shots, &[]), ["a", "b", "c", "d"]);
    }

    #[test]
    fn staggered_cards_group_around_the_leftmost_card_instead_of_chaining() {
        let shots = vec![
            shot("a", 0.0, 900.0),
            shot("b", 140.0, 600.0),
            shot("c", 141.0, 300.0),
            shot("d", 280.0, 0.0),
        ];
        assert_eq!(film_order(shots, &[]), ["b", "a", "d", "c"]);
    }

    #[test]
    fn a_stored_card_width_decides_the_column() {
        let wide = Size::new(1000.0, 200.0).expect("size");
        let shots = vec![
            FilmShot::new("b", Point::new(0.0, 300.0).expect("point"), Some(wide)),
            shot("a", 600.0, 0.0),
        ];
        assert_eq!(film_order(shots, &[]), ["a", "b"]);
    }

    #[test]
    fn a_sequence_successor_follows_its_clip_against_the_position() {
        let row = || {
            vec![
                shot("a", 0.0, 0.0),
                shot("b", 400.0, 0.0),
                shot("c", 800.0, 0.0),
                shot("card", 1200.0, 0.0),
            ]
        };
        assert_eq!(film_order(row(), &[("a", "card")]), ["a", "card", "b", "c"]);
        assert_eq!(
            film_order(row(), &[("card", "a"), ("missing", "b")]),
            ["b", "c", "card", "a"]
        );
    }

    #[test]
    fn a_sequence_cycle_starts_at_the_first_card_by_position() {
        let shots = vec![
            shot("a", 0.0, 0.0),
            shot("b", 400.0, 0.0),
            shot("c", 800.0, 0.0),
        ];
        assert_eq!(
            film_order(shots, &[("a", "c"), ("c", "b"), ("b", "a")]),
            ["a", "c", "b"]
        );
    }
}
