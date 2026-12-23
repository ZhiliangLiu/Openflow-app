use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::{iter, mem, slice};

use serde::{Deserialize, Serialize};

use crate::contracts::{
    NodeKey, SemanticSnapshot, SymbolCategory, SymbolId, SymbolRow, SymbolScope, Target,
    UsageOrigin, is_valid_id, selector_text,
};
use crate::schema::GenerationKind;
use crate::storyboard::{StoryboardRow, parse_storyboard_rows};
use crate::syntax::{SelectorValue, scan_references};

pub const CONTINUITY_LEDGER_PATH: &str = "continuity/events.jsonl";

const FULL_COVERAGE_BPS: u32 = 10_000;
const PRIMARY_KEY: &str = "primary";
const MINIMUM_MENTION_CHARACTERS: usize = 2;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ContinuityAttribute {
    #[default]
    AppearanceVariant,
    Injury,
    HeldItem,
    Knowledge,
    LocationState,
}

impl ContinuityAttribute {
    fn is_single_valued(self) -> bool {
        match self {
            Self::AppearanceVariant | Self::LocationState => true,
            Self::Injury | Self::HeldItem | Self::Knowledge => false,
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ContinuityEventStatus {
    #[default]
    Proposal,
    Confirmed,
    Realized,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ContinuityOperation {
    #[default]
    Set,
    Acquire,
    Lose,
    Clear,
    ConfirmCoverage,
}

impl ContinuityOperation {
    fn asserts_value(self) -> bool {
        match self {
            Self::Set | Self::Acquire => true,
            Self::Lose | Self::Clear | Self::ConfirmCoverage => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContinuityStateEvent {
    pub event_id: String,
    pub episode: String,
    pub scene_id: String,
    pub story_time: String,
    pub broadcast_order: u32,
    #[serde(default)]
    pub entity_id: String,
    pub attribute: ContinuityAttribute,
    pub operation: ContinuityOperation,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    pub source_ref: String,
    #[serde(default)]
    pub status: ContinuityEventStatus,
}

impl ContinuityStateEvent {
    fn validate(&self) -> Result<(), ContinuityLedgerError> {
        let invalid = |field: &'static str, expected: &'static str| {
            Err(ContinuityLedgerError::InvalidEvent {
                event_id: self.event_id.clone(),
                field,
                expected,
            })
        };
        for (field, value) in [
            ("event_id", &self.event_id),
            ("episode", &self.episode),
            ("scene_id", &self.scene_id),
            ("story_time", &self.story_time),
            ("source_ref", &self.source_ref),
        ] {
            if value.is_empty() || value.trim() != value {
                return invalid(field, "non-empty text without surrounding whitespace");
            }
        }
        if is_shot_number(&self.scene_id) {
            return invalid("scene_id", "a script scene such as 1-3, not a shot number");
        }
        let coverage_only = self.operation == ContinuityOperation::ConfirmCoverage;
        if !is_valid_id(&self.entity_id) && !(coverage_only && self.entity_id.is_empty()) {
            return invalid("entity_id", "a symbol id such as hero");
        }
        if self.key.trim() != self.key {
            return invalid("key", "text without surrounding whitespace");
        }
        if coverage_only {
            return Ok(());
        }
        if self.attribute.is_single_valued() {
            if !self.key.is_empty() && self.key != PRIMARY_KEY {
                return invalid("key", "empty or primary for a single-valued attribute");
            }
            if self.operation.asserts_value() && self.value.trim().is_empty() {
                return invalid("value", "the new variant or location state");
            }
        } else if self.key.is_empty() && self.operation != ContinuityOperation::Clear {
            return invalid("key", "an item, injury part or knowledge topic");
        }
        Ok(())
    }

    fn state_key(&self) -> &str {
        if self.attribute.is_single_valued() {
            PRIMARY_KEY
        } else {
            &self.key
        }
    }

    fn contradicts_value_of(&self, other: &Self) -> bool {
        !self.value.is_empty() && !other.value.is_empty() && self.value != other.value
    }

    fn shares_story_point_with(&self, other: &Self) -> bool {
        self.scene_id == other.scene_id && self.story_time == other.story_time
    }
}

fn is_shot_number(scene_id: &str) -> bool {
    let is_number = |text: &str| {
        !text.is_empty() && text.chars().all(|character| character.is_ascii_digit())
    };
    if scene_id.strip_prefix('S').is_some_and(is_number) || scene_id.starts_with('镜') {
        return true;
    }
    scene_id
        .to_ascii_lowercase()
        .strip_prefix("shot")
        .is_some_and(|rest| is_number(rest.trim_start_matches(['-', '_', ' '])))
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContinuityLedgerError {
    InvalidLine {
        line: usize,
        message: String,
    },
    InvalidEvent {
        event_id: String,
        field: &'static str,
        expected: &'static str,
    },
    DuplicateEventId {
        event_id: String,
    },
    Serialization {
        message: String,
    },
}

impl Display for ContinuityLedgerError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLine { line, message } => {
                write!(formatter, "ledger line {line} is not a valid event: {message}")
            }
            Self::InvalidEvent {
                event_id,
                field,
                expected,
            } => write!(
                formatter,
                "event \"{event_id}\" has an invalid {field}: expected {expected}"
            ),
            Self::DuplicateEventId { event_id } => {
                write!(formatter, "event id \"{event_id}\" is already recorded")
            }
            Self::Serialization { message } => {
                write!(formatter, "the event cannot be written: {message}")
            }
        }
    }
}

impl std::error::Error for ContinuityLedgerError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContinuityLedger {
    pub events: Vec<ContinuityStateEvent>,
    pub digest: String,
}

pub fn parse_continuity_ledger(jsonl: &str) -> Result<ContinuityLedger, ContinuityLedgerError> {
    let mut events = Vec::new();
    let mut event_ids = BTreeSet::new();
    for (index, line) in jsonl.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let event = serde_json::from_str::<ContinuityStateEvent>(line).map_err(|error| {
            ContinuityLedgerError::InvalidLine {
                line: index + 1,
                message: error.to_string(),
            }
        })?;
        event.validate()?;
        if !event_ids.insert(event.event_id.clone()) {
            return Err(ContinuityLedgerError::DuplicateEventId {
                event_id: event.event_id,
            });
        }
        events.push(event);
    }
    Ok(ContinuityLedger {
        events,
        digest: blake3::hash(jsonl.as_bytes()).to_hex().to_string(),
    })
}

pub fn append_continuity_events(
    existing_jsonl: &str,
    new_events: &[ContinuityStateEvent],
) -> Result<String, ContinuityLedgerError> {
    let ledger = parse_continuity_ledger(existing_jsonl)?;
    let mut event_ids = ledger
        .events
        .iter()
        .map(|event| event.event_id.as_str())
        .collect::<BTreeSet<_>>();
    let mut updated = existing_jsonl.to_owned();
    for event in new_events {
        event.validate()?;
        if !event_ids.insert(event.event_id.as_str()) {
            return Err(ContinuityLedgerError::DuplicateEventId {
                event_id: event.event_id.clone(),
            });
        }
        let line = serde_json::to_string(event).map_err(|error| {
            ContinuityLedgerError::Serialization {
                message: error.to_string(),
            }
        })?;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(&line);
        updated.push('\n');
    }
    Ok(updated)
}

fn replay_order(ledger: &ContinuityLedger, include_proposals: bool) -> Vec<&ContinuityStateEvent> {
    let mut events = ledger
        .events
        .iter()
        .filter(|event| include_proposals || event.status != ContinuityEventStatus::Proposal)
        .collect::<Vec<_>>();
    events.sort_by(|left, right| {
        left.story_time
            .cmp(&right.story_time)
            .then(left.broadcast_order.cmp(&right.broadcast_order))
    });
    events
}

fn coverage_ratio_bps(covered: usize, total: usize) -> u32 {
    if total == 0 {
        return 0;
    }
    let ratio = covered.min(total) as u128 * u128::from(FULL_COVERAGE_BPS) / total as u128;
    u32::try_from(ratio).unwrap_or(FULL_COVERAGE_BPS)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct EntityContinuityState {
    pub appearance_variant: Option<String>,
    pub active_injuries: BTreeMap<String, String>,
    pub held_items: BTreeMap<String, String>,
    pub known_facts: BTreeMap<String, String>,
    pub location_state: Option<String>,
}

impl EntityContinuityState {
    fn apply(&mut self, event: &ContinuityStateEvent) {
        match event.attribute {
            ContinuityAttribute::AppearanceVariant => {
                apply_single_value(&mut self.appearance_variant, event);
            }
            ContinuityAttribute::LocationState => {
                apply_single_value(&mut self.location_state, event);
            }
            ContinuityAttribute::Injury => apply_keyed_value(&mut self.active_injuries, event),
            ContinuityAttribute::HeldItem => apply_keyed_value(&mut self.held_items, event),
            ContinuityAttribute::Knowledge => apply_keyed_value(&mut self.known_facts, event),
        }
    }
}

fn apply_single_value(current: &mut Option<String>, event: &ContinuityStateEvent) {
    match event.operation {
        ContinuityOperation::Set | ContinuityOperation::Acquire => {
            *current = Some(event.value.clone());
        }
        ContinuityOperation::Lose | ContinuityOperation::Clear => *current = None,
        ContinuityOperation::ConfirmCoverage => {}
    }
}

fn apply_keyed_value(current: &mut BTreeMap<String, String>, event: &ContinuityStateEvent) {
    match event.operation {
        ContinuityOperation::Set | ContinuityOperation::Acquire => {
            current.insert(event.key.clone(), event.value.clone());
        }
        ContinuityOperation::Lose | ContinuityOperation::Clear => {
            if event.key.is_empty() {
                current.clear();
            } else {
                current.remove(&event.key);
            }
        }
        ContinuityOperation::ConfirmCoverage => {}
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct MaterializedContinuityView {
    pub derived_from_event_count: usize,
    pub derived_from_digest: String,
    pub story_time: String,
    pub covered_scenes: BTreeSet<String>,
    pub coverage_ratio_bps: u32,
    pub entities: BTreeMap<String, EntityContinuityState>,
}

impl MaterializedContinuityView {
    pub fn is_fresh_for(&self, ledger_digest: &str) -> bool {
        self.derived_from_digest == ledger_digest
    }
}

pub fn derive_state_at(
    ledger: &ContinuityLedger,
    story_time_inclusive: &str,
    include_proposals: bool,
    known_scenes: &[String],
) -> MaterializedContinuityView {
    let events = replay_order(ledger, include_proposals)
        .into_iter()
        .filter(|event| event.story_time.as_str() <= story_time_inclusive)
        .collect::<Vec<_>>();
    let mut entities = BTreeMap::<String, EntityContinuityState>::new();
    for event in events.iter().filter(|event| !event.entity_id.is_empty()) {
        entities
            .entry(event.entity_id.clone())
            .or_default()
            .apply(event);
    }
    let covered_scenes = events
        .iter()
        .map(|event| event.scene_id.clone())
        .collect::<BTreeSet<_>>();
    let covered_known_scenes = known_scenes
        .iter()
        .filter(|scene| covered_scenes.contains(*scene))
        .count();
    MaterializedContinuityView {
        derived_from_event_count: events.len(),
        derived_from_digest: ledger.digest.clone(),
        story_time: story_time_inclusive.to_owned(),
        coverage_ratio_bps: coverage_ratio_bps(covered_known_scenes, known_scenes.len()),
        covered_scenes,
        entities,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct InformationGap {
    pub topic: String,
    pub known_by: Vec<String>,
    pub unknown_by: Vec<String>,
}

pub fn derive_info_gap_matrix(view: &MaterializedContinuityView) -> Vec<InformationGap> {
    let topics = view
        .entities
        .values()
        .flat_map(|state| state.known_facts.keys())
        .collect::<BTreeSet<_>>();
    topics
        .into_iter()
        .map(|topic| {
            let mut gap = InformationGap {
                topic: topic.clone(),
                ..InformationGap::default()
            };
            for (entity, state) in &view.entities {
                if state.known_facts.contains_key(topic) {
                    gap.known_by.push(entity.clone());
                } else {
                    gap.unknown_by.push(entity.clone());
                }
            }
            gap
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ContinuityCheckVerdict {
    ConfirmedConflict,
    #[default]
    Indeterminate,
    NoConfirmedConflict,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ContinuityFinding {
    pub verdict: ContinuityCheckVerdict,
    pub code: String,
    pub message: String,
    pub scene_ids: Vec<String>,
    pub entity_id: Option<String>,
    pub attribute: Option<ContinuityAttribute>,
    pub key: Option<String>,
    pub story_time: Option<String>,
    pub event_ids: Vec<String>,
    pub source_refs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ContinuityCheckReport {
    pub verdict: ContinuityCheckVerdict,
    pub findings: Vec<ContinuityFinding>,
    pub covered_scenes: BTreeSet<String>,
    pub uncovered_scenes: Vec<String>,
    pub coverage_ratio_bps: u32,
    pub checked_event_count: usize,
    pub ledger_digest: String,
}

pub fn run_continuity_check(
    ledger: &ContinuityLedger,
    expected_scenes: &[String],
    include_proposals: bool,
) -> ContinuityCheckReport {
    let events = replay_order(ledger, include_proposals);
    let covered_scenes = events
        .iter()
        .map(|event| event.scene_id.clone())
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let expected = expected_scenes
        .iter()
        .map(|scene| scene.trim())
        .filter(|scene| !scene.is_empty() && seen.insert(*scene))
        .collect::<Vec<_>>();
    let uncovered_scenes = expected
        .iter()
        .filter(|scene| !covered_scenes.contains(**scene))
        .map(|scene| (*scene).to_owned())
        .collect::<Vec<_>>();
    let coverage_gap = coverage_finding(
        ledger,
        events.is_empty(),
        expected.is_empty(),
        &uncovered_scenes,
    );
    let replay_verdict = if coverage_gap.is_some() {
        ContinuityCheckVerdict::Indeterminate
    } else {
        ContinuityCheckVerdict::ConfirmedConflict
    };
    let mut findings = contradictory_values(&events);
    findings.extend(
        replay_conflicts(&merge_status_progressions(&events))
            .into_iter()
            .map(|finding| ContinuityFinding {
                verdict: replay_verdict,
                ..finding
            }),
    );
    findings.extend(coverage_gap);
    let has_conflict = findings
        .iter()
        .any(|finding| finding.verdict == ContinuityCheckVerdict::ConfirmedConflict);
    let verdict = if has_conflict {
        ContinuityCheckVerdict::ConfirmedConflict
    } else if findings.is_empty() {
        ContinuityCheckVerdict::NoConfirmedConflict
    } else {
        ContinuityCheckVerdict::Indeterminate
    };
    ContinuityCheckReport {
        verdict,
        findings,
        coverage_ratio_bps: coverage_ratio_bps(
            expected.len() - uncovered_scenes.len(),
            expected.len(),
        ),
        covered_scenes,
        uncovered_scenes,
        checked_event_count: events.len(),
        ledger_digest: ledger.digest.clone(),
    }
}

fn coverage_finding(
    ledger: &ContinuityLedger,
    nothing_checked: bool,
    nothing_expected: bool,
    uncovered_scenes: &[String],
) -> Option<ContinuityFinding> {
    let mut message = if !uncovered_scenes.is_empty() {
        format!(
            "coverage insufficient — cannot determine continuity for uncovered scenes: {}",
            uncovered_scenes.join(", ")
        )
    } else if nothing_checked {
        "coverage insufficient — the ledger has no events to check".to_owned()
    } else if nothing_expected {
        "coverage unknown — no expected scenes were given, so unrecorded scenes cannot be ruled out"
            .to_owned()
    } else {
        return None;
    };
    let proposed_only = uncovered_scenes
        .iter()
        .filter(|scene| ledger.events.iter().any(|event| event.scene_id == **scene))
        .map(String::as_str)
        .collect::<Vec<_>>();
    if !proposed_only.is_empty() {
        message.push_str(&format!(
            "; recorded only as unchecked proposals: {}",
            proposed_only.join(", ")
        ));
    }
    Some(ContinuityFinding {
        verdict: ContinuityCheckVerdict::Indeterminate,
        code: "coverage_insufficient".to_owned(),
        message,
        scene_ids: uncovered_scenes.to_vec(),
        ..ContinuityFinding::default()
    })
}

fn confirmed_conflict(
    code: &str,
    event: &ContinuityStateEvent,
    earlier: &[&ContinuityStateEvent],
    message: String,
) -> ContinuityFinding {
    let involved = || earlier.iter().copied().chain([event]);
    ContinuityFinding {
        verdict: ContinuityCheckVerdict::ConfirmedConflict,
        code: code.to_owned(),
        message,
        scene_ids: vec![event.scene_id.clone()],
        entity_id: Some(event.entity_id.clone()),
        attribute: Some(event.attribute),
        key: Some(event.state_key().to_owned()),
        story_time: Some(event.story_time.clone()),
        event_ids: involved().map(|event| event.event_id.clone()).collect(),
        source_refs: involved().map(|event| event.source_ref.clone()).collect(),
    }
}

fn contradictory_values(events: &[&ContinuityStateEvent]) -> Vec<ContinuityFinding> {
    let mut groups = BTreeMap::<_, Vec<&ContinuityStateEvent>>::new();
    for event in events.iter().copied() {
        if event.operation.asserts_value() && !event.value.is_empty() {
            groups
                .entry((
                    event.story_time.as_str(),
                    event.scene_id.as_str(),
                    event.entity_id.as_str(),
                    event.attribute,
                    event.state_key(),
                ))
                .or_default()
                .push(event);
        } else if event.operation == ContinuityOperation::Clear {
            groups.retain(|(story_time, scene_id, entity_id, attribute, key), _| {
                *story_time != event.story_time.as_str()
                    || *scene_id != event.scene_id.as_str()
                    || *entity_id != event.entity_id.as_str()
                    || *attribute != event.attribute
                    || !(event.key.is_empty() || *key == event.state_key())
            });
        }
    }
    groups
        .into_values()
        .filter_map(|group| {
            let values = group
                .iter()
                .map(|event| event.value.as_str())
                .collect::<BTreeSet<_>>();
            if values.len() < 2 {
                return None;
            }
            let (event, earlier) = group.split_last()?;
            let values = values.into_iter().collect::<Vec<_>>().join("\", \"");
            Some(confirmed_conflict(
                "contradictory_values",
                event,
                earlier,
                format!(
                    "{} has contradictory values \"{values}\" at one point of scene {}",
                    event.entity_id, event.scene_id
                ),
            ))
        })
        .collect()
}

fn merge_status_progressions<'a>(
    events: &[&'a ContinuityStateEvent],
) -> Vec<&'a ContinuityStateEvent> {
    let mut merged = Vec::<&ContinuityStateEvent>::new();
    let mut positions = BTreeMap::new();
    for event in events.iter().copied() {
        let change = (
            event.story_time.as_str(),
            event.scene_id.as_str(),
            event.entity_id.as_str(),
            event.attribute,
            event.operation,
            event.state_key(),
            event.value.as_str(),
        );
        let recorded = positions
            .get(&change)
            .and_then(|position: &usize| merged.get_mut(*position))
            .filter(|recorded| recorded.status != event.status);
        match recorded {
            Some(recorded) => {
                if event.status > recorded.status {
                    *recorded = event;
                }
            }
            None => {
                positions.insert(change, merged.len());
                merged.push(event);
            }
        }
    }
    merged
}

#[derive(Clone, Copy)]
struct TrackedState<'a> {
    active: bool,
    last: &'a ContinuityStateEvent,
}

type TrackedStates<'a> = BTreeMap<(ContinuityAttribute, &'a str, &'a str), TrackedState<'a>>;

fn replay_conflicts(events: &[&ContinuityStateEvent]) -> Vec<ContinuityFinding> {
    let mut tracked = TrackedStates::new();
    let mut findings = Vec::new();
    for event in events.iter().copied() {
        if event.attribute.is_single_valued() {
            continue;
        }
        match event.operation {
            ContinuityOperation::ConfirmCoverage => {}
            ContinuityOperation::Set | ContinuityOperation::Acquire => {
                findings.extend(assertion_conflict(&tracked, event));
                findings.extend(other_holder_conflict(events, &tracked, event));
                tracked.insert(
                    (
                        event.attribute,
                        event.key.as_str(),
                        event.entity_id.as_str(),
                    ),
                    TrackedState {
                        active: true,
                        last: event,
                    },
                );
            }
            ContinuityOperation::Lose | ContinuityOperation::Clear => {
                let removed = tracked
                    .iter()
                    .filter(|((attribute, key, entity), state)| {
                        state.active
                            && *attribute == event.attribute
                            && *entity == event.entity_id.as_str()
                            && (event.key.is_empty() || *key == event.key.as_str())
                    })
                    .map(|(address, _)| *address)
                    .collect::<Vec<_>>();
                if removed.is_empty() {
                    findings.extend(missing_state_conflict(event));
                }
                for address in removed {
                    tracked.insert(
                        address,
                        TrackedState {
                            active: false,
                            last: event,
                        },
                    );
                }
            }
        }
    }
    findings
}

fn missing_state_conflict(event: &ContinuityStateEvent) -> Option<ContinuityFinding> {
    match event.attribute {
        ContinuityAttribute::HeldItem if !event.key.is_empty() => Some(confirmed_conflict(
            "item_not_held",
            event,
            &[],
            format!(
                "{} loses \"{}\" in scene {} without holding it",
                event.entity_id, event.key, event.scene_id
            ),
        )),
        ContinuityAttribute::Injury if !event.key.is_empty() => Some(confirmed_conflict(
            "injury_not_recorded",
            event,
            &[],
            format!(
                "{} heals injury \"{}\" in scene {} but no such injury is active",
                event.entity_id, event.key, event.scene_id
            ),
        )),
        ContinuityAttribute::HeldItem
        | ContinuityAttribute::Injury
        | ContinuityAttribute::Knowledge
        | ContinuityAttribute::AppearanceVariant
        | ContinuityAttribute::LocationState => None,
    }
}

fn assertion_conflict(
    tracked: &TrackedStates<'_>,
    event: &ContinuityStateEvent,
) -> Option<ContinuityFinding> {
    let previous = tracked.get(&(
        event.attribute,
        event.key.as_str(),
        event.entity_id.as_str(),
    ))?;
    let restates = event.operation == ContinuityOperation::Set;
    let contradicts = previous.active && event.contradicts_value_of(previous.last);
    let corrects = previous.last.operation == ContinuityOperation::Clear;
    if (contradicts || corrects) && event.shares_story_point_with(previous.last) {
        return None;
    }
    match event.attribute {
        ContinuityAttribute::HeldItem => {
            if restates && !previous.active {
                return Some(confirmed_conflict(
                    "item_not_held",
                    event,
                    &[previous.last],
                    format!(
                        "{} uses \"{}\" in scene {} after losing it",
                        event.entity_id, event.key, event.scene_id
                    ),
                ));
            }
            let conflicting_source =
                contradicts || event.source_ref != previous.last.source_ref;
            (!restates && previous.active && conflicting_source).then(|| {
                confirmed_conflict(
                    "item_already_held",
                    event,
                    &[previous.last],
                    format!(
                        "{} acquires \"{}\" in scene {} while already holding it",
                        event.entity_id, event.key, event.scene_id
                    ),
                )
            })
        }
        ContinuityAttribute::Injury | ContinuityAttribute::Knowledge => {
            let settled = previous.last.status != ContinuityEventStatus::Proposal;
            (restates && settled && (contradicts || !previous.active)).then(|| {
                confirmed_conflict(
                    "settled_state_reversed",
                    event,
                    &[previous.last],
                    format!(
                        "{} \"{}\" in scene {} reverses the state settled in scene {} without an event in between",
                        event.entity_id, event.key, event.scene_id, previous.last.scene_id
                    ),
                )
            })
        }
        ContinuityAttribute::AppearanceVariant | ContinuityAttribute::LocationState => None,
    }
}

fn other_holder_conflict(
    events: &[&ContinuityStateEvent],
    tracked: &TrackedStates<'_>,
    event: &ContinuityStateEvent,
) -> Option<ContinuityFinding> {
    if event.attribute != ContinuityAttribute::HeldItem {
        return None;
    }
    let already_held = tracked
        .get(&(
            event.attribute,
            event.key.as_str(),
            event.entity_id.as_str(),
        ))
        .is_some_and(|state| state.active);
    if already_held {
        return None;
    }
    let holder = tracked
        .iter()
        .filter(|((attribute, key, entity), state)| {
            state.active
                && *attribute == event.attribute
                && *key == event.key.as_str()
                && *entity != event.entity_id.as_str()
        })
        .map(|(_, state)| state.last)
        .find(|holder| {
            !events.iter().any(|other| {
                !other.operation.asserts_value()
                    && other.operation != ContinuityOperation::ConfirmCoverage
                    && other.attribute == event.attribute
                    && other.entity_id == holder.entity_id
                    && other.story_time == event.story_time
                    && (other.key.is_empty() || other.key == event.key)
            })
        })?;
    Some(confirmed_conflict(
        "item_held_elsewhere",
        event,
        &[holder],
        format!(
            "{} has \"{}\" in scene {} while {} still holds it",
            event.entity_id, event.key, event.scene_id, holder.entity_id
        ),
    ))
}

#[derive(Clone, Debug, Default)]
struct SceneSpan {
    scene_id: Option<String>,
    numbered: bool,
    level: usize,
    range: Range<usize>,
}

fn scene_spans(markdown: &str) -> Vec<SceneSpan> {
    let mut spans = Vec::new();
    let mut current = SceneSpan::default();
    let mut open_fence: Option<(char, usize)> = None;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let line = line.trim();
        let fence = fence_marker(line);
        if let Some((marker, length)) = open_fence {
            if fence.is_some_and(|(other, count)| other == marker && count >= length) {
                open_fence = None;
            }
            continue;
        }
        open_fence = fence;
        let text = line.trim_start_matches('#');
        let level = line.len() - text.len();
        if fence.is_some() || !(1..=6).contains(&level) || !text.starts_with(char::is_whitespace) {
            continue;
        }
        let number = scene_number(text);
        let numbered = number.is_some();
        let scene_id = number.or_else(|| heading_anchor(text)).map(str::to_owned);
        let nested = current.scene_id.is_some() && level > current.level;
        if nested && !numbered && (current.numbered || scene_id.is_none()) {
            continue;
        }
        current.range.end = start;
        spans.push(mem::replace(
            &mut current,
            SceneSpan {
                scene_id,
                numbered,
                level,
                range: start..start,
            },
        ));
    }
    current.range.end = markdown.len();
    spans.push(current);
    spans
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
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

fn scene_number(heading: &str) -> Option<&str> {
    let token = heading.split_whitespace().next()?;
    let (episode, scene) = token.split_once('-')?;
    let numbered = !episode.is_empty()
        && episode.chars().all(|character| character.is_ascii_digit())
        && scene.starts_with(|character: char| character.is_ascii_digit())
        && scene
            .chars()
            .all(|character| character.is_ascii_alphanumeric());
    numbered.then_some(token)
}

fn heading_anchor(heading: &str) -> Option<&str> {
    let (_, anchor) = heading.trim_end().strip_suffix('}')?.rsplit_once("{#")?;
    is_valid_id(anchor).then_some(anchor)
}

fn scene_at(spans: &[SceneSpan], offset: usize) -> Option<String> {
    spans
        .iter()
        .find(|span| span.range.contains(&offset))
        .and_then(|span| span.scene_id.clone())
}

fn is_script_document(markdown: &str) -> bool {
    let mut lines = markdown.trim_start_matches('\u{feff}').lines().map(str::trim);
    lines.next() == Some("---")
        && lines
            .take_while(|line| *line != "---")
            .filter_map(|line| line.strip_prefix("kind:"))
            .filter_map(|value| value.split(" #").next())
            .any(|value| value.trim().trim_matches(['"', '\'']) == "script")
}

fn documents(snapshot: &SemanticSnapshot) -> Vec<(&SymbolRow, &str)> {
    let mut documents = snapshot
        .root_symbols()
        .filter(|row| row.category() == SymbolCategory::Document)
        .filter_map(|row| Some((row, snapshot.text(row.file())?)))
        .collect::<Vec<_>>();
    documents.sort_by(|(left, _), (right, _)| left.address().cmp(right.address()));
    documents
}

pub fn script_scene_ids(snapshot: &SemanticSnapshot) -> Vec<String> {
    let mut scenes = Vec::<(&str, String, bool)>::new();
    for (row, text) in documents(snapshot) {
        if !is_script_document(text) {
            continue;
        }
        let spans = scene_spans(text);
        let numbered = spans.iter().any(|span| span.numbered);
        let recorded = scenes.len();
        for (index, span) in spans.iter().enumerate() {
            let is_container = spans
                .get(index + 1)
                .is_some_and(|next| next.level > span.level);
            if span.numbered == numbered
                && (numbered || !is_container)
                && let Some(scene_id) = &span.scene_id
            {
                scenes.push((row.address(), scene_id.clone(), numbered));
            }
        }
        if scenes.len() == recorded {
            scenes.push((row.address(), row.address().to_owned(), true));
        }
    }
    let mut seen = BTreeSet::new();
    scenes
        .iter()
        .map(|(document, scene_id, numbered)| {
            let shared = !numbered
                && scenes
                    .iter()
                    .any(|(other, other_scene, _)| other != document && other_scene == scene_id);
            if shared {
                format!("{document}/{scene_id}")
            } else {
                scene_id.clone()
            }
        })
        .filter(|scene_id| seen.insert(scene_id.clone()))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ImpactTier {
    #[default]
    DescOrAnchor,
    MediaImage,
    NameOnly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ImpactSubject {
    #[default]
    GenerationNode,
    Entity,
    Document,
    StoryboardRow,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ContinuityImpactItem {
    pub tier: ImpactTier,
    pub hop_distance: usize,
    pub subject: ImpactSubject,
    pub address: String,
    pub path: String,
    pub scene_id: Option<String>,
    pub shot_id: Option<String>,
    pub clip_node_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ContinuityImpactReport {
    pub root: String,
    pub changed_selector: Option<String>,
    pub items: Vec<ContinuityImpactItem>,
    pub ambiguous_clip_nodes: BTreeSet<String>,
}

impl ContinuityImpactReport {
    pub fn items_in(&self, tier: ImpactTier) -> impl Iterator<Item = &ContinuityImpactItem> {
        self.items.iter().filter(move |item| item.tier == tier)
    }
}

pub fn compute_impact_of(
    snapshot: &SemanticSnapshot,
    root_entity_or_node: &SymbolId,
    changed_selector: Option<SelectorValue>,
) -> ContinuityImpactReport {
    let mut walk = ImpactWalk::new(snapshot, root_entity_or_node);
    for key in walk.roots.clone() {
        walk.start(&key, changed_selector);
    }
    while let Some((step, tier, hop_distance)) = walk.queue.pop_front() {
        walk.advance(&step, tier, hop_distance);
    }
    ContinuityImpactReport {
        root: root_entity_or_node.to_string(),
        changed_selector: changed_selector.map(selector_text),
        items: walk.strongest_items(),
        ambiguous_clip_nodes: walk.ambiguous_clip_nodes,
    }
}

fn root_keys(snapshot: &SemanticSnapshot, id: &SymbolId) -> Vec<NodeKey> {
    let global = NodeKey::global(id.clone());
    if snapshot.row_by_key(&global).is_some() {
        return vec![global];
    }
    snapshot
        .generation_nodes()
        .filter(|row| row.root() == id)
        .map(SymbolRow::node_key)
        .collect()
}

fn output_tier(target: &SymbolRow) -> ImpactTier {
    match target.category() {
        SymbolCategory::Document | SymbolCategory::Section => ImpactTier::DescOrAnchor,
        SymbolCategory::GenerationNode if target.generation_kind() == Some(GenerationKind::Text) => {
            ImpactTier::DescOrAnchor
        }
        SymbolCategory::GenerationNode
        | SymbolCategory::Project
        | SymbolCategory::Entity
        | SymbolCategory::Variant
        | SymbolCategory::Media
        | SymbolCategory::TimeMarker => ImpactTier::MediaImage,
    }
}

fn rewritten_tier(row: &SymbolRow) -> ImpactTier {
    match row.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => ImpactTier::DescOrAnchor,
        SymbolCategory::Project
        | SymbolCategory::Media
        | SymbolCategory::GenerationNode
        | SymbolCategory::Document
        | SymbolCategory::Section
        | SymbolCategory::TimeMarker => output_tier(row),
    }
}

fn selector_tier(selector: SelectorValue, target: &SymbolRow) -> Option<ImpactTier> {
    match selector {
        SelectorValue::Name => Some(ImpactTier::NameOnly),
        SelectorValue::Summary | SelectorValue::Desc | SelectorValue::Anchor => {
            Some(ImpactTier::DescOrAnchor)
        }
        SelectorValue::Image
        | SelectorValue::Output
        | SelectorValue::First
        | SelectorValue::Last
        | SelectorValue::Time(_)
        | SelectorValue::Frame(_)
        | SelectorValue::Ratio(_) => Some(output_tier(target)),
        SelectorValue::Unknown => None,
    }
}

fn consumed_tiers(
    selector: Option<SelectorValue>,
    origin: UsageOrigin,
    target: &SymbolRow,
) -> Vec<ImpactTier> {
    if let Some(tier) = selector.and_then(|selector| selector_tier(selector, target)) {
        return vec![tier];
    }
    match origin {
        UsageOrigin::Input => vec![output_tier(target)],
        UsageOrigin::EntityDescription | UsageOrigin::EntitySummary => vec![ImpactTier::NameOnly],
        UsageOrigin::DocumentBody => match target.category() {
            SymbolCategory::Media | SymbolCategory::TimeMarker => {
                vec![ImpactTier::MediaImage, ImpactTier::NameOnly]
            }
            SymbolCategory::Project
            | SymbolCategory::Entity
            | SymbolCategory::Variant
            | SymbolCategory::GenerationNode
            | SymbolCategory::Document
            | SymbolCategory::Section => vec![ImpactTier::DescOrAnchor, ImpactTier::NameOnly],
        },
        UsageOrigin::Prompt | UsageOrigin::OutputBody | UsageOrigin::Other => {
            match target.category() {
                SymbolCategory::Entity | SymbolCategory::Variant => vec![
                    ImpactTier::DescOrAnchor,
                    ImpactTier::MediaImage,
                    ImpactTier::NameOnly,
                ],
                SymbolCategory::Project
                | SymbolCategory::Media
                | SymbolCategory::GenerationNode
                | SymbolCategory::Document
                | SymbolCategory::Section
                | SymbolCategory::TimeMarker => vec![output_tier(target), ImpactTier::NameOnly],
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ChangedContent {
    Everything,
    Only(ImpactTier),
    Rewritten {
        content: ImpactTier,
        cause: ImpactTier,
    },
}

impl ChangedContent {
    fn reaching(self, consumed: &[ImpactTier]) -> Option<ImpactTier> {
        match self {
            Self::Everything => consumed.first().copied(),
            Self::Only(tier) => consumed.contains(&tier).then_some(tier),
            Self::Rewritten { content, cause } => {
                consumed.contains(&content).then_some(match cause {
                    ImpactTier::NameOnly => ImpactTier::NameOnly,
                    ImpactTier::DescOrAnchor | ImpactTier::MediaImage => content,
                })
            }
        }
    }

    fn reaching_rows_of(self, clip: &SymbolRow) -> Option<ImpactTier> {
        match self {
            Self::Rewritten { cause, .. } => Some(cause),
            Self::Everything | Self::Only(_) => self.reaching(&[output_tier(clip)]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ImpactStep {
    Symbol(NodeKey),
    StoryboardRow(usize),
}

struct StoryboardEntry {
    path: String,
    document: String,
    scene_id: Option<String>,
    row: StoryboardRow,
    targets: Vec<Target>,
    prose: String,
}

type ImpactPlace = (ImpactSubject, String, Option<String>, usize);

struct ImpactWalk<'a> {
    snapshot: &'a SemanticSnapshot,
    roots: Vec<NodeKey>,
    storyboard: Vec<StoryboardEntry>,
    queue: VecDeque<(ImpactStep, ImpactTier, usize)>,
    visited: BTreeSet<(ImpactStep, ImpactTier)>,
    items: BTreeMap<(ImpactPlace, ImpactTier), ContinuityImpactItem>,
    ambiguous_clip_nodes: BTreeSet<String>,
}

impl<'a> ImpactWalk<'a> {
    fn new(snapshot: &'a SemanticSnapshot, root: &SymbolId) -> Self {
        Self {
            snapshot,
            roots: root_keys(snapshot, root),
            storyboard: storyboard_entries(snapshot),
            queue: VecDeque::new(),
            visited: BTreeSet::new(),
            items: BTreeMap::new(),
            ambiguous_clip_nodes: BTreeSet::new(),
        }
    }

    fn start(&mut self, key: &NodeKey, changed_selector: Option<SelectorValue>) {
        let Some(row) = self.snapshot.row_by_key(key) else {
            return;
        };
        let changed = changed_selector
            .and_then(|selector| selector_tier(selector, row))
            .map_or(ChangedContent::Everything, ChangedContent::Only);
        self.propagate(key, changed, 0);
        if row.category() == SymbolCategory::Entity
            && changed.reaching(&[ImpactTier::NameOnly]).is_some()
        {
            self.reach_plain_mentions(row);
        }
        if row.category() == SymbolCategory::Document
            && let Some(tier) = changed.reaching(&[ImpactTier::DescOrAnchor])
        {
            self.reach_scenes_of(row, tier);
        }
    }

    fn advance(&mut self, step: &ImpactStep, tier: ImpactTier, hop_distance: usize) {
        match step {
            ImpactStep::Symbol(key) => {
                if let Some(row) = self.snapshot.row_by_key(key) {
                    let changed = ChangedContent::Rewritten {
                        content: rewritten_tier(row),
                        cause: tier,
                    };
                    self.propagate(key, changed, hop_distance);
                }
            }
            ImpactStep::StoryboardRow(index) => {
                let clip = self
                    .storyboard
                    .get(*index)
                    .and_then(|entry| entry.row.clip_node_id.clone());
                if let Some(clip) = clip {
                    let mut nodes = self.clip_nodes(&clip);
                    match (nodes.pop(), nodes.is_empty()) {
                        (Some(node), true) => {
                            self.reach(ImpactStep::Symbol(node), tier, hop_distance + 1, None);
                        }
                        (Some(_), false) => {
                            self.ambiguous_clip_nodes.insert(clip.to_string());
                        }
                        (None, _) => {}
                    }
                }
            }
        }
    }

    fn clip_nodes(&self, clip: &SymbolId) -> Vec<NodeKey> {
        self.snapshot
            .generation_nodes()
            .filter(|row| row.root() == clip)
            .filter(|row| match row.scope() {
                SymbolScope::Global | SymbolScope::Canvas(_) => true,
                SymbolScope::Scratch(_) => false,
            })
            .map(SymbolRow::node_key)
            .collect()
    }

    fn propagate(&mut self, key: &NodeKey, changed: ChangedContent, hop_distance: usize) {
        let snapshot = self.snapshot;
        let Some(row) = snapshot.row_by_key(key) else {
            return;
        };
        let next_hop = hop_distance + 1;
        for dependent in snapshot.dependents_in(key) {
            let Some(owner) = snapshot.row_by_key(dependent) else {
                continue;
            };
            let spans = match owner.category() {
                SymbolCategory::Document => snapshot
                    .text(owner.file())
                    .map(scene_spans)
                    .unwrap_or_default(),
                SymbolCategory::Project
                | SymbolCategory::Entity
                | SymbolCategory::Variant
                | SymbolCategory::Media
                | SymbolCategory::GenerationNode
                | SymbolCategory::Section
                | SymbolCategory::TimeMarker => Vec::new(),
            };
            for usage in snapshot.file_usages.get(owner.file()).into_iter().flatten() {
                if usage.role() == Some("sequence")
                    || usage.scope() != key.scope()
                    || usage.target().root() != Some(key.id())
                {
                    continue;
                }
                let target = snapshot
                    .row_in_scope(usage.scope(), usage.resolved_address())
                    .unwrap_or(row);
                let consumed = consumed_tiers(usage.target().selector(), usage.origin(), target);
                if let Some(tier) = changed.reaching(&consumed) {
                    self.reach(
                        ImpactStep::Symbol(dependent.clone()),
                        tier,
                        next_hop,
                        scene_at(&spans, usage.range().start),
                    );
                }
            }
        }
        for (index, tier) in self.storyboard_rows_using(key, row, changed) {
            self.reach(ImpactStep::StoryboardRow(index), tier, next_hop, None);
        }
    }

    fn storyboard_rows_using(
        &self,
        key: &NodeKey,
        row: &SymbolRow,
        changed: ChangedContent,
    ) -> Vec<(usize, ImpactTier)> {
        let mut rows = Vec::new();
        let generated = (row.category() == SymbolCategory::GenerationNode
            && self.clip_nodes(key.id()) == [key.clone()])
        .then(|| changed.reaching_rows_of(row))
        .flatten();
        for (index, entry) in self.storyboard.iter().enumerate() {
            if let Some(tier) = generated
                && entry.row.clip_node_id.as_ref() == Some(key.id())
            {
                rows.push((index, tier));
            }
            if !key.scope().is_global() {
                continue;
            }
            for target in &entry.targets {
                if target.root() != Some(key.id()) {
                    continue;
                }
                let target_row = self.snapshot.row(&target.address_text()).unwrap_or(row);
                let consumed =
                    consumed_tiers(target.selector(), UsageOrigin::DocumentBody, target_row);
                if let Some(tier) = changed.reaching(&consumed) {
                    rows.push((index, tier));
                }
            }
        }
        rows
    }

    fn reach_plain_mentions(&mut self, root: &SymbolRow) {
        let snapshot = self.snapshot;
        let names = iter::once(root.display_name())
            .chain(root.aliases().iter().map(String::as_str))
            .filter(|name| name.chars().count() >= MINIMUM_MENTION_CHARACTERS)
            .collect::<Vec<_>>();
        let mentions = |prose: &str| names.iter().any(|name| mentions_name(prose, name));
        for node in snapshot.generation_nodes() {
            if node
                .generation_prompt()
                .is_some_and(|prompt| mentions(&without_references(prompt)))
            {
                self.reach(
                    ImpactStep::Symbol(node.node_key()),
                    ImpactTier::NameOnly,
                    1,
                    None,
                );
            }
        }
        for (document, text) in documents(snapshot) {
            for span in scene_spans(text) {
                if text
                    .get(span.range)
                    .is_some_and(|section| mentions(&without_references(section)))
                {
                    self.reach(
                        ImpactStep::Symbol(document.node_key()),
                        ImpactTier::NameOnly,
                        1,
                        span.scene_id,
                    );
                }
            }
        }
        let rows = self
            .storyboard
            .iter()
            .enumerate()
            .filter(|(_, entry)| mentions(&entry.prose))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        for index in rows {
            self.reach(ImpactStep::StoryboardRow(index), ImpactTier::NameOnly, 1, None);
        }
    }

    fn reach_scenes_of(&mut self, document: &SymbolRow, tier: ImpactTier) {
        let text = self.snapshot.text(document.file()).unwrap_or_default();
        let scenes = if is_script_document(text) {
            scene_spans(text)
                .into_iter()
                .filter_map(|span| span.scene_id)
                .collect::<BTreeSet<_>>()
        } else {
            BTreeSet::new()
        };
        let rows = self
            .storyboard
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry.path == document.file()
                    || entry
                        .scene_id
                        .as_ref()
                        .is_some_and(|scene_id| scenes.contains(scene_id))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        for index in rows {
            self.reach(ImpactStep::StoryboardRow(index), tier, 1, None);
        }
    }

    fn reach(
        &mut self,
        step: ImpactStep,
        tier: ImpactTier,
        hop_distance: usize,
        scene_id: Option<String>,
    ) {
        if let ImpactStep::Symbol(key) = &step
            && self.roots.contains(key)
        {
            return;
        }
        let Some((place, item)) = self.describe(&step, tier, hop_distance, scene_id) else {
            return;
        };
        self.items.entry((place, tier)).or_insert(item);
        if self.visited.insert((step.clone(), tier)) {
            self.queue.push_back((step, tier, hop_distance));
        }
    }

    fn describe(
        &self,
        step: &ImpactStep,
        tier: ImpactTier,
        hop_distance: usize,
        scene_id: Option<String>,
    ) -> Option<(ImpactPlace, ContinuityImpactItem)> {
        let (index, item) = match step {
            ImpactStep::Symbol(key) => {
                let row = self.snapshot.row_by_key(key)?;
                let subject = match row.category() {
                    SymbolCategory::Entity => ImpactSubject::Entity,
                    SymbolCategory::GenerationNode => ImpactSubject::GenerationNode,
                    SymbolCategory::Document => ImpactSubject::Document,
                    SymbolCategory::Project
                    | SymbolCategory::Variant
                    | SymbolCategory::Media
                    | SymbolCategory::Section
                    | SymbolCategory::TimeMarker => return None,
                };
                let item = ContinuityImpactItem {
                    tier,
                    hop_distance,
                    subject,
                    address: row.qualified_address(),
                    path: row.file().to_owned(),
                    scene_id,
                    ..ContinuityImpactItem::default()
                };
                (0, item)
            }
            ImpactStep::StoryboardRow(index) => {
                let entry = self.storyboard.get(*index)?;
                let item = ContinuityImpactItem {
                    tier,
                    hop_distance,
                    subject: ImpactSubject::StoryboardRow,
                    address: entry.document.clone(),
                    path: entry.path.clone(),
                    scene_id: entry.scene_id.clone(),
                    shot_id: Some(entry.row.shot_id.clone()),
                    clip_node_id: entry.row.clip_node_id.as_ref().map(SymbolId::to_string),
                };
                (*index, item)
            }
        };
        let place = (
            item.subject,
            item.address.clone(),
            item.scene_id.clone(),
            index,
        );
        Some((place, item))
    }

    fn strongest_items(&self) -> Vec<ContinuityImpactItem> {
        let is_redundant = |place: &ImpactPlace, tier: ImpactTier| {
            tier == ImpactTier::NameOnly
                && [ImpactTier::DescOrAnchor, ImpactTier::MediaImage]
                    .into_iter()
                    .any(|stronger| self.items.contains_key(&(place.clone(), stronger)))
        };
        let mut items = self
            .items
            .iter()
            .filter(|((place, tier), _)| !is_redundant(place, *tier))
            .map(|(_, item)| item.clone())
            .collect::<Vec<_>>();
        items.sort_by_key(|item| (item.tier, item.hop_distance));
        items
    }
}

fn storyboard_entries(snapshot: &SemanticSnapshot) -> Vec<StoryboardEntry> {
    let mut entries = Vec::new();
    for (document, text) in documents(snapshot) {
        for span in scene_spans(text) {
            let section = text.get(span.range).unwrap_or_default();
            for row in parse_storyboard_rows(section) {
                let cells = [
                    row.visual_task.as_str(),
                    &row.camera,
                    &row.opening_state,
                    &row.action,
                    &row.ending_state,
                    &row.audio_dialogue,
                    &row.assets,
                ]
                .join("\n");
                entries.push(StoryboardEntry {
                    path: document.file().to_owned(),
                    document: document.address().to_owned(),
                    scene_id: span.scene_id.clone(),
                    targets: reference_targets(&cells),
                    prose: without_references(&cells),
                    row,
                });
            }
        }
    }
    entries
}

fn reference_targets(text: &str) -> Vec<Target> {
    let whole = 0..text.len();
    scan_references(text, slice::from_ref(&whole))
        .filter_map(|reference| Target::parse(&reference.canonical()).ok())
        .collect()
}

fn without_references(text: &str) -> String {
    let whole = 0..text.len();
    let mut prose = String::with_capacity(text.len());
    let mut cursor = 0;
    for reference in scan_references(text, slice::from_ref(&whole)) {
        let span = reference.span();
        prose.push_str(text.get(cursor..span.start).unwrap_or_default());
        prose.push('\n');
        cursor = span.end;
    }
    prose.push_str(text.get(cursor..).unwrap_or_default());
    prose
}

fn mentions_name(prose: &str, name: &str) -> bool {
    let continues_word = |left: Option<char>, right: Option<char>| {
        left.is_some_and(|character| character.is_ascii_alphanumeric())
            && right.is_some_and(|character| character.is_ascii_alphanumeric())
    };
    prose.match_indices(name).any(|(start, matched)| {
        let before = prose.get(..start).and_then(|text| text.chars().next_back());
        let after = prose
            .get(start + matched.len()..)
            .and_then(|text| text.chars().next());
        !continues_word(before, matched.chars().next())
            && !continues_word(matched.chars().next_back(), after)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::compiler::{parse_source, update_snapshot};
    use crate::contracts::{
        MarkdownField, MarkdownFrontMatter, MarkdownSourceView, SemanticUpdate, SourceFile,
    };

    #[expect(
        clippy::too_many_arguments,
        reason = "each replay fixture states every field the check reads"
    )]
    fn event(
        event_id: &str,
        scene_id: &str,
        story_time: &str,
        entity_id: &str,
        attribute: ContinuityAttribute,
        operation: ContinuityOperation,
        key: &str,
        value: &str,
    ) -> ContinuityStateEvent {
        ContinuityStateEvent {
            event_id: event_id.to_owned(),
            episode: "ep01".to_owned(),
            scene_id: scene_id.to_owned(),
            story_time: story_time.to_owned(),
            broadcast_order: 1,
            entity_id: entity_id.to_owned(),
            attribute,
            operation,
            key: key.to_owned(),
            value: value.to_owned(),
            source_ref: format!("docs/ep01-script.md:{event_id}"),
            status: ContinuityEventStatus::Confirmed,
        }
    }

    fn ledger(events: &[ContinuityStateEvent]) -> ContinuityLedger {
        let text = append_continuity_events("", events).expect("ledger text");
        parse_continuity_ledger(&text).expect("ledger")
    }

    fn scenes(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn conflict_codes(report: &ContinuityCheckReport) -> Vec<&str> {
        report
            .findings
            .iter()
            .filter(|finding| finding.verdict == ContinuityCheckVerdict::ConfirmedConflict)
            .map(|finding| finding.code.as_str())
            .collect()
    }

    #[test]
    fn appending_keeps_existing_lines_and_rejects_reused_event_ids() {
        let first = event(
            "e1",
            "1-1",
            "t0010",
            "hero",
            ContinuityAttribute::HeldItem,
            ContinuityOperation::Acquire,
            "sword",
            "drawn",
        );
        let second = ContinuityStateEvent {
            event_id: "e2".to_owned(),
            operation: ContinuityOperation::Lose,
            ..first.clone()
        };
        let existing = append_continuity_events("", slice::from_ref(&first)).expect("first");
        let unterminated = existing.trim_end();
        let updated =
            append_continuity_events(unterminated, slice::from_ref(&second)).expect("second");
        assert!(updated.starts_with(&existing));
        let parsed = parse_continuity_ledger(&updated).expect("parsed");
        assert_eq!(parsed.events, vec![first.clone(), second.clone()]);
        assert_ne!(
            parsed.digest,
            parse_continuity_ledger(&existing).expect("existing").digest
        );
        for (text, events) in [
            (updated.as_str(), vec![first.clone()]),
            ("", vec![second.clone(), second.clone()]),
        ] {
            assert!(matches!(
                append_continuity_events(text, &events),
                Err(ContinuityLedgerError::DuplicateEventId { .. })
            ));
        }
        assert!(matches!(
            parse_continuity_ledger(&format!("{existing}{existing}")),
            Err(ContinuityLedgerError::DuplicateEventId { .. })
        ));
        assert!(matches!(
            parse_continuity_ledger(&format!("{existing}not json\n")),
            Err(ContinuityLedgerError::InvalidLine { line: 2, .. })
        ));
    }

    #[test]
    fn events_are_anchored_to_scenes_and_carry_the_fields_replay_needs() {
        let valid = event(
            "e1",
            "1-1",
            "t0010",
            "hero",
            ContinuityAttribute::Injury,
            ContinuityOperation::Acquire,
            "left-arm",
            "cut",
        );
        for (field, invalid) in [
            (
                "event_id",
                ContinuityStateEvent {
                    event_id: String::new(),
                    ..valid.clone()
                },
            ),
            (
                "scene_id",
                ContinuityStateEvent {
                    scene_id: "shot02".to_owned(),
                    ..valid.clone()
                },
            ),
            (
                "scene_id",
                ContinuityStateEvent {
                    scene_id: "S02".to_owned(),
                    ..valid.clone()
                },
            ),
            (
                "entity_id",
                ContinuityStateEvent {
                    entity_id: String::new(),
                    ..valid.clone()
                },
            ),
            (
                "key",
                ContinuityStateEvent {
                    key: String::new(),
                    ..valid.clone()
                },
            ),
        ] {
            match append_continuity_events("", &[invalid]) {
                Err(ContinuityLedgerError::InvalidEvent { field: actual, .. }) => {
                    assert_eq!(actual, field);
                }
                other => panic!("{field}: {other:?}"),
            }
        }
        for scene_id in ["1-3", "sc03", "s03"] {
            let accepted = ContinuityStateEvent {
                scene_id: scene_id.to_owned(),
                ..valid.clone()
            };
            assert!(append_continuity_events("", &[accepted]).is_ok(), "{scene_id}");
        }
    }

    #[test]
    fn flashbacks_apply_at_their_story_time() {
        let present = ContinuityStateEvent {
            broadcast_order: 1,
            ..event(
                "present",
                "1-1",
                "day10-08:00",
                "hero",
                ContinuityAttribute::AppearanceVariant,
                ContinuityOperation::Set,
                "",
                "scarred",
            )
        };
        let flashback = ContinuityStateEvent {
            broadcast_order: 7,
            ..event(
                "flashback",
                "1-7",
                "day01-20:00",
                "hero",
                ContinuityAttribute::AppearanceVariant,
                ContinuityOperation::Set,
                "primary",
                "young",
            )
        };
        let ledger = ledger(&[present, flashback]);
        let variant_at = |story_time: &str| {
            derive_state_at(&ledger, story_time, false, &[])
                .entities
                .get("hero")
                .and_then(|state| state.appearance_variant.clone())
        };
        assert_eq!(variant_at("day00"), None);
        assert_eq!(variant_at("day01-20:00").as_deref(), Some("young"));
        assert_eq!(variant_at("day10-08:00").as_deref(), Some("scarred"));
        let early = derive_state_at(&ledger, "day05", false, &scenes(&["1-1", "1-7"]));
        assert_eq!(early.derived_from_event_count, 1);
        assert_eq!(early.covered_scenes, BTreeSet::from(["1-7".to_owned()]));
        assert_eq!(early.coverage_ratio_bps, 5_000);
        for unrecorded in [Vec::new(), scenes(&["1-1", "1-2"])] {
            assert_eq!(
                derive_state_at(&ledger, "day05", false, &unrecorded).coverage_ratio_bps,
                0
            );
        }
    }

    #[test]
    fn views_go_stale_with_the_ledger_and_expose_who_knows_what() {
        let secret = event(
            "secret",
            "1-1",
            "t0010",
            "hero",
            ContinuityAttribute::Knowledge,
            ContinuityOperation::Acquire,
            "letter",
            "the letter is forged",
        );
        let rival = event(
            "rival",
            "1-1",
            "t0010",
            "rival",
            ContinuityAttribute::LocationState,
            ContinuityOperation::Set,
            "",
            "at the inn",
        );
        let hint = ContinuityStateEvent {
            event_id: "hint".to_owned(),
            entity_id: "rival".to_owned(),
            story_time: "t0020".to_owned(),
            status: ContinuityEventStatus::Proposal,
            ..secret.clone()
        };
        let text = append_continuity_events("", &[secret, rival]).expect("ledger text");
        let before = parse_continuity_ledger(&text).expect("ledger");
        let view = derive_state_at(&before, "t0020", false, &[]);
        assert!(view.is_fresh_for(&before.digest));
        let after = parse_continuity_ledger(
            &append_continuity_events(&text, &[hint]).expect("appended text"),
        )
        .expect("ledger");
        assert!(!view.is_fresh_for(&after.digest));
        let gap = |known_by: &[&str], unknown_by: &[&str]| {
            vec![InformationGap {
                topic: "letter".to_owned(),
                known_by: scenes(known_by),
                unknown_by: scenes(unknown_by),
            }]
        };
        assert_eq!(derive_info_gap_matrix(&view), gap(&["hero"], &["rival"]));
        let settled = derive_state_at(&after, "t0020", false, &[]);
        assert_eq!(derive_info_gap_matrix(&settled), gap(&["hero"], &["rival"]));
        let proposed = derive_state_at(&after, "t0020", true, &[]);
        assert_eq!(derive_info_gap_matrix(&proposed), gap(&["hero", "rival"], &[]));
    }

    #[test]
    fn check_confirms_only_states_the_replay_contradicts() {
        use ContinuityAttribute::{AppearanceVariant, HeldItem, Injury, Knowledge};
        use ContinuityOperation::{Acquire, Clear, Lose, Set};
        let at = |time: &str,
                  entity: &str,
                  attribute: ContinuityAttribute,
                  operation: ContinuityOperation,
                  key: &str,
                  value: &str| {
            event(
                &format!("{time}-{entity}-{operation:?}-{value}"),
                "1-1",
                time,
                entity,
                attribute,
                operation,
                key,
                value,
            )
        };
        for (name, events, expected) in [
            (
                "losing an item nobody gave",
                vec![at("t1", "hero", HeldItem, Lose, "sword", "")],
                vec!["item_not_held"],
            ),
            (
                "using an item after losing it",
                vec![
                    at("t1", "hero", HeldItem, Acquire, "sword", ""),
                    at("t2", "hero", HeldItem, Lose, "sword", ""),
                    at("t3", "hero", HeldItem, Set, "sword", ""),
                ],
                vec!["item_not_held"],
            ),
            (
                "acquiring a held item again",
                vec![
                    at("t1", "hero", HeldItem, Acquire, "sword", "from the smith"),
                    at("t2", "hero", HeldItem, Acquire, "sword", "from the king"),
                ],
                vec!["item_already_held"],
            ),
            (
                "taking an item someone else still holds",
                vec![
                    at("t1", "hero", HeldItem, Acquire, "sword", ""),
                    at("t2", "rival", HeldItem, Acquire, "sword", ""),
                ],
                vec!["item_held_elsewhere"],
            ),
            (
                "handing an item over",
                vec![
                    at("t1", "hero", HeldItem, Acquire, "sword", ""),
                    at("t2", "rival", HeldItem, Acquire, "sword", ""),
                    at("t2", "hero", HeldItem, Lose, "sword", ""),
                ],
                vec![],
            ),
            (
                "healing an unrecorded injury",
                vec![at("t1", "hero", Injury, Clear, "arm", "")],
                vec!["injury_not_recorded"],
            ),
            (
                "an injury that heals without an event",
                vec![
                    at("t1", "hero", Injury, Acquire, "arm", "cut"),
                    at("t2", "hero", Injury, Set, "arm", "unhurt"),
                ],
                vec!["settled_state_reversed"],
            ),
            (
                "knowledge that changes without an event",
                vec![
                    at("t1", "hero", Knowledge, Acquire, "killer", "the rival"),
                    at("t2", "hero", Knowledge, Set, "killer", "nobody"),
                ],
                vec!["settled_state_reversed"],
            ),
            (
                "an injury that worsens and heals",
                vec![
                    at("t1", "hero", Injury, Acquire, "arm", "cut"),
                    at("t2", "hero", Injury, Acquire, "arm", "infected"),
                    at("t3", "hero", Injury, Clear, "arm", ""),
                ],
                vec![],
            ),
            (
                "two looks at one point",
                vec![
                    at("t1", "hero", AppearanceVariant, Set, "", "robe"),
                    at("t1", "hero", AppearanceVariant, Set, "primary", "armor"),
                ],
                vec!["contradictory_values"],
            ),
            (
                "a look corrected at one point",
                vec![
                    at("t1", "hero", AppearanceVariant, Set, "", "robe"),
                    at("t1", "hero", AppearanceVariant, Clear, "", ""),
                    at("t1", "hero", AppearanceVariant, Set, "", "armor"),
                ],
                vec![],
            ),
            (
                "an injury corrected at one point",
                vec![
                    at("t1", "hero", Injury, Acquire, "arm", "cut"),
                    at("t1", "hero", Injury, Clear, "arm", ""),
                    at("t1", "hero", Injury, Set, "arm", "burnt"),
                ],
                vec![],
            ),
            (
                "an item corrected at one point",
                vec![
                    at("t1", "hero", HeldItem, Acquire, "sword", "drawn"),
                    at("t1", "hero", HeldItem, Clear, "sword", ""),
                    at("t1", "hero", HeldItem, Set, "sword", "sheathed"),
                ],
                vec![],
            ),
            (
                "two injuries recorded for one place at one point",
                vec![
                    at("t1", "hero", Injury, Set, "arm", "cut"),
                    at("t1", "hero", Injury, Set, "arm", "burnt"),
                ],
                vec!["contradictory_values"],
            ),
        ] {
            let report = run_continuity_check(&ledger(&events), &scenes(&["1-1"]), false);
            assert_eq!(conflict_codes(&report), expected, "{name}");
            assert_eq!(
                report.verdict,
                if expected.is_empty() {
                    ContinuityCheckVerdict::NoConfirmedConflict
                } else {
                    ContinuityCheckVerdict::ConfirmedConflict
                },
                "{name}"
            );
        }
    }

    #[test]
    fn check_replays_flashbacks_and_status_progressions_without_false_conflicts() {
        let lose = event(
            "lose",
            "1-1",
            "t0020",
            "hero",
            ContinuityAttribute::HeldItem,
            ContinuityOperation::Lose,
            "sword",
            "",
        );
        let realized = ContinuityStateEvent {
            event_id: "lose-realized".to_owned(),
            status: ContinuityEventStatus::Realized,
            ..lose.clone()
        };
        let flashback = ContinuityStateEvent {
            event_id: "acquire".to_owned(),
            scene_id: "1-5".to_owned(),
            story_time: "t0010".to_owned(),
            broadcast_order: 9,
            operation: ContinuityOperation::Acquire,
            ..lose.clone()
        };
        let report = run_continuity_check(
            &ledger(&[lose, realized, flashback]),
            &scenes(&["1-1", "1-5"]),
            false,
        );
        assert_eq!(report.findings, Vec::new());
        assert_eq!(report.verdict, ContinuityCheckVerdict::NoConfirmedConflict);
        assert_eq!(report.coverage_ratio_bps, 10_000);
    }

    #[test]
    fn check_is_indeterminate_wherever_scenes_were_not_recorded() {
        let inspected = event(
            "inspected",
            "1-1",
            "t0010",
            "",
            ContinuityAttribute::AppearanceVariant,
            ContinuityOperation::ConfirmCoverage,
            "",
            "",
        );
        let proposal = ContinuityStateEvent {
            event_id: "proposal".to_owned(),
            scene_id: "1-2".to_owned(),
            status: ContinuityEventStatus::Proposal,
            ..inspected.clone()
        };
        let recorded = ledger(&[inspected, proposal]);
        let report = run_continuity_check(&recorded, &scenes(&["1-1", "1-2", "1-3"]), false);
        assert_eq!(report.verdict, ContinuityCheckVerdict::Indeterminate);
        assert_eq!(report.uncovered_scenes, scenes(&["1-2", "1-3"]));
        assert_eq!(report.coverage_ratio_bps, 3_333);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].scene_ids, scenes(&["1-2", "1-3"]));
        assert!(report.findings[0].message.contains("1-2, 1-3"));
        assert!(report.findings[0].message.ends_with("proposals: 1-2"));
        assert_eq!(
            run_continuity_check(&recorded, &scenes(&["1-1"]), false).verdict,
            ContinuityCheckVerdict::NoConfirmedConflict
        );
        for expected in [Vec::new(), scenes(&["1-1"])] {
            assert_eq!(
                run_continuity_check(&ContinuityLedger::default(), &expected, false).verdict,
                ContinuityCheckVerdict::Indeterminate
            );
        }
        assert_eq!(
            run_continuity_check(&recorded, &[], false).verdict,
            ContinuityCheckVerdict::Indeterminate
        );
    }

    #[test]
    fn uncovered_scenes_downgrade_only_conflicts_they_could_explain() {
        let lose = event(
            "lose",
            "1-1",
            "t0020",
            "hero",
            ContinuityAttribute::HeldItem,
            ContinuityOperation::Lose,
            "sword",
            "",
        );
        let looks = ["robe", "armor"].map(|value| {
            event(
                value,
                "1-1",
                "t0010",
                "hero",
                ContinuityAttribute::AppearanceVariant,
                ContinuityOperation::Set,
                "",
                value,
            )
        });
        let expected = scenes(&["1-1", "1-2"]);
        let unexplained = run_continuity_check(&ledger(slice::from_ref(&lose)), &expected, false);
        assert_eq!(unexplained.verdict, ContinuityCheckVerdict::Indeterminate);
        assert_eq!(conflict_codes(&unexplained), Vec::<&str>::new());
        assert_eq!(
            unexplained
                .findings
                .iter()
                .map(|finding| finding.code.as_str())
                .collect::<Vec<_>>(),
            ["item_not_held", "coverage_insufficient"]
        );
        let contradictory = run_continuity_check(&ledger(&looks), &expected, false);
        assert_eq!(
            contradictory.verdict,
            ContinuityCheckVerdict::ConfirmedConflict
        );
        assert_eq!(conflict_codes(&contradictory), ["contradictory_values"]);
    }

    const STORYBOARD: &str = "---
id: ep01-storyboard
kind: storyboard
name: Board
---

## 1-3 Platform {#s03}

| Shot number | Clip / input mode | Duration | Join | Viewing task | Camera | Opening state | Picture & action | Ending state | Dialogue / sound | Assets |
|---|---|---|---|---|---|---|---|---|---|---|
| S01 | shot03 / text only | 4s | Cut | Rain | Wide | Empty | Rain falls | Empty | Rain | @{hero} |
| S02 | shot04 / text only | 4s | Cut | Train | Wide | Empty | Train leaves | Empty | Train | |

## 1-4 Street {#s04}

| Shot number | Clip / input mode | Duration | Join | Viewing task | Camera | Opening state | Picture & action | Ending state | Dialogue / sound | Assets |
|---|---|---|---|---|---|---|---|---|---|---|
| S03 | shot05 / text only | 4s | Cut | Call | Wide | Empty | A voice calls | Empty | Lin Xiao! | |
";

    const SCRIPT: &str = "---
id: ep01-script
kind: script
name: Script
---

# Episode {#ep01}

## 1-3 Night, platform {#s03}

Rain.

### Beat {#beat}

```
## 1-9 quoted
```
";

    fn document_view(text: &str) -> MarkdownSourceView {
        let field = |name: &str| {
            let start = text.find(name).expect("field") + name.len();
            let end = start + text[start..].find('\n').expect("line end");
            MarkdownField::new(&text[start..end], start..end)
        };
        let body = text.rfind("---\n\n").expect("front matter end") + 4;
        MarkdownSourceView::new("rev-1")
            .with_front_matter(
                MarkdownFrontMatter::new()
                    .with_id(field("id: "))
                    .with_kind(field("kind: "))
                    .with_name(field("name: ")),
            )
            .with_scannable_ranges(iter::once(body..text.len()).collect())
    }

    fn snapshot() -> SemanticSnapshot {
        let mut update = SemanticUpdate::new();
        let mut add = |path: &str, text: &str, view: Option<MarkdownSourceView>| {
            let file = SourceFile::new(
                path.to_owned(),
                "rev-1".to_owned(),
                Arc::from(text.as_bytes()),
            );
            update = mem::take(&mut update).with_file(parse_source(file, view));
        };
        add(
            "entities/hero.xml",
            "<entity id=\"hero\" kind=\"character\" name=\"Lin Xiao\"><variant id=\"default\" name=\"Default\"><desc>Black hair</desc><media id=\"front\" src=\"media/imports/hero.png\" /></variant></entity>",
            None,
        );
        for (id, tag, body) in [
            ("portrait", "image-gen", "<prompt>@{hero#desc}</prompt>"),
            ("anchored", "image-gen", "<prompt>@{hero#anchor}</prompt>"),
            ("closeup", "image-gen", "<prompt>@{hero#image}</prompt>"),
            ("card", "image-gen", "<prompt>Title @{hero#name}</prompt>"),
            (
                "shot01",
                "video-gen",
                "<inputs><ref role=\"first-frame\" target=\"portrait#image\" /></inputs><prompt>walk</prompt>",
            ),
            (
                "shot02",
                "video-gen",
                "<inputs><ref role=\"first-frame\" target=\"shot01#last\" /></inputs><prompt>stop</prompt>",
            ),
            (
                "insert",
                "video-gen",
                "<inputs><ref role=\"sequence\" target=\"shot01\" /></inputs><prompt>sky</prompt>",
            ),
            ("shot03", "video-gen", "<prompt>rain</prompt>"),
            ("shot04", "video-gen", "<prompt>train</prompt>"),
            ("shot05", "video-gen", "<prompt>street</prompt>"),
        ] {
            add(
                &format!("canvases/main/nodes/{id}.xml"),
                &format!(
                    "<{tag} id=\"{id}\" name=\"{id}\"><params provider=\"studio\" model=\"preview\" />{body}</{tag}>"
                ),
                None,
            );
        }
        for (path, text) in [
            ("docs/ep01-storyboard.md", STORYBOARD),
            ("docs/ep01-script.md", SCRIPT),
        ] {
            add(path, text, Some(document_view(text)));
        }
        update_snapshot(None, update)
    }

    fn impact(root: &str, selector: Option<SelectorValue>) -> Vec<(ImpactTier, usize, String)> {
        let root = SymbolId::parse(root).expect("root");
        let mut items = compute_impact_of(&snapshot(), &root, selector)
            .items
            .into_iter()
            .map(|item| {
                let place = match item.shot_id {
                    Some(shot) => format!("{} {shot}", item.scene_id.unwrap_or_default()),
                    None => item.address.replace("canvas:main::", ""),
                };
                (item.tier, item.hop_distance, place)
            })
            .collect::<Vec<_>>();
        items.sort();
        items
    }

    fn expected_impact(items: &[(ImpactTier, usize, &str)]) -> Vec<(ImpactTier, usize, String)> {
        let mut items = items
            .iter()
            .map(|(tier, hop_distance, place)| (*tier, *hop_distance, (*place).to_owned()))
            .collect::<Vec<_>>();
        items.sort();
        items
    }

    #[test]
    fn impact_is_stratified_by_the_selector_each_consumer_reads() {
        use ImpactTier::{DescOrAnchor, MediaImage, NameOnly};
        let name_only = [
            (NameOnly, 1, "card"),
            (NameOnly, 1, "1-4 S03"),
            (NameOnly, 1, "ep01-storyboard"),
            (NameOnly, 2, "shot05"),
        ];
        let mut everything = vec![
            (DescOrAnchor, 1, "portrait"),
            (DescOrAnchor, 1, "anchored"),
            (DescOrAnchor, 1, "ep01-storyboard"),
            (DescOrAnchor, 1, "1-3 S01"),
            (DescOrAnchor, 2, "shot03"),
            (MediaImage, 1, "closeup"),
            (MediaImage, 2, "shot01"),
            (MediaImage, 3, "shot02"),
        ];
        everything.extend(name_only);
        assert_eq!(impact("hero", None), expected_impact(&everything));
        assert_eq!(
            impact("hero", Some(SelectorValue::Image)),
            expected_impact(&[(MediaImage, 1, "closeup")])
        );
        let mut renamed = vec![
            (NameOnly, 1, "ep01-storyboard"),
            (NameOnly, 1, "1-3 S01"),
            (NameOnly, 2, "shot03"),
        ];
        renamed.extend(name_only);
        assert_eq!(
            impact("hero", Some(SelectorValue::Name)),
            expected_impact(&renamed)
        );
        assert_eq!(
            impact("shot01", Some(SelectorValue::Last)),
            expected_impact(&[(MediaImage, 1, "shot02")])
        );
    }

    #[test]
    fn script_scenes_bridge_to_storyboard_rows_and_clip_nodes() {
        use ImpactTier::DescOrAnchor;
        assert_eq!(script_scene_ids(&snapshot()), scenes(&["1-3"]));
        assert_eq!(
            impact("ep01-script", None),
            expected_impact(&[
                (DescOrAnchor, 1, "1-3 S01"),
                (DescOrAnchor, 1, "1-3 S02"),
                (DescOrAnchor, 2, "shot03"),
                (DescOrAnchor, 2, "shot04"),
            ])
        );
    }
}
