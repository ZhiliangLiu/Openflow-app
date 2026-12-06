use chrono::{Datelike, TimeZone, Utc};
use chrono_tz::Tz;

use crate::contracts::{AgentError, Automation, AutomationInput, AutomationSchedule};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct StoredAutomation {
    pub directory: String,
    pub task: Automation,
    #[serde(default)]
    pub manual: Option<bool>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AutomationDocument {
    pub records: Vec<StoredAutomation>,
}

impl AutomationDocument {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, AgentError> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| AgentError::AutomationStoreInvalid)?;
        let array = value.as_array().ok_or(AgentError::AutomationStoreInvalid)?;
        let mut records = Vec::with_capacity(array.len());
        for item in array {
            let record: StoredAutomation = serde_json::from_value(item.clone())
                .map_err(|_| AgentError::AutomationStoreInvalid)?;
            if !std::path::Path::new(&record.directory).is_absolute() {
                return Err(AgentError::AutomationStoreInvalid);
            }
            records.push(record);
        }
        Ok(Self { records })
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, AgentError> {
        serde_json::to_vec(&self.records).map_err(|_| AgentError::AutomationStoreInvalid)
    }

    pub(crate) fn find(&self, id: &str) -> Option<&StoredAutomation> {
        self.records.iter().find(|record| record.task.id == id)
    }

    pub(crate) fn find_mut(&mut self, id: &str) -> Option<&mut StoredAutomation> {
        self.records.iter_mut().find(|record| record.task.id == id)
    }

    pub(crate) fn remove(&mut self, id: &str) -> Option<StoredAutomation> {
        let position = self
            .records
            .iter()
            .position(|record| record.task.id == id)?;
        Some(self.records.remove(position))
    }
}

pub(crate) fn validate_input(input: &AutomationInput) -> Result<(), AgentError> {
    let name = input.name.trim();
    let prompt = input.prompt.trim();
    if name.is_empty()
        || name.chars().count() > 120
        || prompt.is_empty()
        || prompt.chars().count() > 8000
        || input.provider_id.is_empty()
        || input.provider_id.len() > 256
        || input.model_id.is_empty()
        || input.model_id.len() > 256
    {
        return Err(AgentError::InvalidCommand("automation".to_owned()));
    }
    match &input.schedule {
        AutomationSchedule::Once { at } => {
            if *at < 0 || *at > 253_402_300_799_999 {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            }
        }
        AutomationSchedule::Interval { every_seconds } => {
            if !(300..=2_147_483_647).contains(every_seconds) {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            }
        }
        AutomationSchedule::Daily { time, time_zone } => {
            validate_wall_time(time, time_zone)?;
        }
        AutomationSchedule::Weekly {
            time,
            time_zone,
            weekdays,
        } => {
            validate_wall_time(time, time_zone)?;
            if weekdays.is_empty()
                || weekdays.len() > 7
                || weekdays.iter().any(|day| !(1..=7).contains(day))
            {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            }
        }
    }
    Ok(())
}

fn validate_wall_time(time: &str, time_zone: &str) -> Result<(), AgentError> {
    let (hour, minute) = parse_wall_time(time)?;
    if hour >= 24 || minute >= 60 || time_zone.is_empty() || time_zone.len() > 128 {
        return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
    }
    if time_zone.parse::<Tz>().is_err() {
        return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
    }
    Ok(())
}

pub(crate) fn next_schedule_at(
    schedule: &AutomationSchedule,
    after_ms: i64,
    anchor_ms: i64,
) -> Result<Option<i64>, AgentError> {
    match schedule {
        AutomationSchedule::Once { at } => Ok(if *at > after_ms { Some(*at) } else { None }),
        AutomationSchedule::Interval { every_seconds } => {
            if !(300..=2_147_483_647).contains(every_seconds) {
                return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
            }
            let interval = (*every_seconds as i64) * 1000;
            let slots = (after_ms - anchor_ms) / interval + 1;
            let slots = slots.max(1);
            Ok(Some(
                anchor_ms.saturating_add(slots.saturating_mul(interval)),
            ))
        }
        AutomationSchedule::Daily { time, time_zone } => {
            next_wall_time(time, time_zone, &[], after_ms)
        }
        AutomationSchedule::Weekly {
            time,
            time_zone,
            weekdays,
        } => next_wall_time(time, time_zone, weekdays, after_ms),
    }
}

fn next_wall_time(
    time: &str,
    time_zone: &str,
    weekdays: &[u8],
    after_ms: i64,
) -> Result<Option<i64>, AgentError> {
    validate_wall_time(time, time_zone)?;
    let time_zone: Tz = time_zone
        .parse()
        .map_err(|_| AgentError::InvalidCommand("automation_schedule".to_owned()))?;
    let (hour, minute) = parse_wall_time(time)?;
    let after = Utc
        .timestamp_millis_opt(after_ms)
        .single()
        .ok_or(AgentError::InvalidCommand("automation_schedule".to_owned()))?;
    let local = after.with_timezone(&time_zone);
    let mut date = local.date_naive();
    for _ in 0..370 {
        let matches =
            weekdays.is_empty() || weekdays.contains(&(date.weekday().number_from_monday() as u8));
        if matches {
            let naive = date
                .and_hms_opt(hour as u32, minute as u32, 0)
                .ok_or(AgentError::InvalidCommand("automation_schedule".to_owned()))?;
            match time_zone.from_local_datetime(&naive) {
                chrono::LocalResult::Single(instant) => {
                    let instant = instant.timestamp_millis();
                    if instant > after_ms {
                        return Ok(Some(instant));
                    }
                }
                chrono::LocalResult::Ambiguous(early, late) => {
                    let instant = early.timestamp_millis().min(late.timestamp_millis());
                    if instant > after_ms {
                        return Ok(Some(instant));
                    }
                }
                chrono::LocalResult::None => {}
            }
        }
        let Some(next) = date.succ_opt() else {
            break;
        };
        date = next;
    }
    Ok(None)
}

fn parse_wall_time(time: &str) -> Result<(u8, u8), AgentError> {
    if time.len() != 5 || time.as_bytes().get(2) != Some(&b':') {
        return Err(AgentError::InvalidCommand("automation_schedule".to_owned()));
    }
    let (hour, minute) = time
        .split_once(':')
        .ok_or(AgentError::InvalidCommand("automation_schedule".to_owned()))?;
    let hour = hour
        .parse::<u8>()
        .map_err(|_| AgentError::InvalidCommand("automation_schedule".to_owned()))?;
    let minute = minute
        .parse::<u8>()
        .map_err(|_| AgentError::InvalidCommand("automation_schedule".to_owned()))?;
    Ok((hour, minute))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::AutomationSchedule;
    use chrono::Timelike;

    #[test]
    fn once_is_strictly_after_now() {
        let schedule = AutomationSchedule::Once { at: 1000 };
        assert_eq!(next_schedule_at(&schedule, 999, 0).unwrap(), Some(1000));
        assert_eq!(next_schedule_at(&schedule, 1000, 0).unwrap(), None);
    }

    #[test]
    fn interval_uses_created_at_anchor() {
        let schedule = AutomationSchedule::Interval { every_seconds: 300 };
        assert_eq!(next_schedule_at(&schedule, 0, 0).unwrap(), Some(300_000));
        assert_eq!(
            next_schedule_at(&schedule, 600_000, 0).unwrap(),
            Some(900_000)
        );
    }

    #[test]
    fn daily_uses_iana_zone_and_skips_missing_wall_time() {
        let schedule = AutomationSchedule::Daily {
            time: "09:00".to_owned(),
            time_zone: "America/New_York".to_owned(),
        };
        let after = chrono::DateTime::parse_from_rfc3339("2026-03-08T12:00:00Z")
            .unwrap()
            .timestamp_millis();
        let next = next_schedule_at(&schedule, after, 0).unwrap().unwrap();
        let local = Utc
            .timestamp_millis_opt(next)
            .single()
            .unwrap()
            .with_timezone(&"America/New_York".parse::<Tz>().unwrap());
        assert_eq!(local.hour(), 9);
    }

    #[test]
    fn automation_document_round_trip_preserves_unknown_fields() {
        let json = r#"[{"directory":"/tmp/project","manual":true,"unknown":1,"task":{"id":"a","revision":1,"name":"n","prompt":"p","schedule":{"kind":"interval","everySeconds":300},"providerId":"p","modelId":"m","enabled":true,"createdAt":1,"nextRunAt":301000,"runs":[],"other":true}}]"#;
        let document = AutomationDocument::parse(json.as_bytes()).unwrap();
        assert_eq!(document.records.len(), 1);
        let encoded = document.encode().unwrap();
        let text = String::from_utf8(encoded).unwrap();
        assert!(text.contains("\"unknown\":1"));
        assert!(text.contains("\"other\":true"));
        assert!(text.contains("\"everySeconds\":300"));
    }
}

#[cfg(test)]
mod fixture_tests {
    use super::*;

    #[test]
    fn documented_automation_fixture_round_trips_unknown_fields() {
        let bytes = include_bytes!("../tests/fixtures/agent-automations.json");
        let document = AutomationDocument::parse(bytes).unwrap();
        assert_eq!(document.records.len(), 1);
        let encoded = document.encode().unwrap();
        let text = String::from_utf8(encoded).unwrap();
        assert!(text.contains("\"unknown\":1"));
        assert!(text.contains("\"other\":true"));
        assert!(text.contains("\"timeZone\":\"America/New_York\""));
    }
}
