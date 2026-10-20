use std::str::FromStr;

use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use cron::Schedule;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScheduleError {
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduleKind {
    Cron,
    Interval,
    Once,
}

impl ScheduleKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cron => "cron",
            Self::Interval => "interval",
            Self::Once => "once",
        }
    }

    pub fn from_str(value: &str) -> Self {
        match value {
            "interval" => Self::Interval,
            "once" => Self::Once,
            _ => Self::Cron,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParsedSchedule {
    pub kind: ScheduleKind,
    pub expression: String,
    pub interval_seconds: Option<i64>,
    pub once_at: Option<DateTime<Utc>>,
}

pub fn parse_timezone(timezone: &str) -> Result<Tz, ScheduleError> {
    Tz::from_str(timezone.trim())
        .map_err(|_| ScheduleError::Invalid(format!("unknown timezone: {timezone}")))
}

pub fn parse_duration(value: &str) -> Result<i64, ScheduleError> {
    let value = value.trim();
    let split = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let amount: i64 = value[..split]
        .parse()
        .map_err(|_| ScheduleError::Invalid("duration must look like 30m, 2h or 1d".into()))?;
    let unit = value[split..].trim().to_ascii_lowercase();
    let seconds = match unit.as_str() {
        "s" => amount,
        "m" => amount * 60,
        "h" => amount * 3600,
        "d" => amount * 86400,
        _ => {
            return Err(ScheduleError::Invalid(
                "duration must look like 30m, 2h or 1d".into(),
            ));
        }
    };
    if seconds < 10 {
        return Err(ScheduleError::Invalid(
            "duration must be at least 10 seconds".into(),
        ));
    }
    Ok(seconds)
}

pub fn parse_schedule(schedule: &str, timezone: &str) -> Result<ParsedSchedule, ScheduleError> {
    let value = schedule.trim();
    if value.is_empty() {
        return Err(ScheduleError::Invalid("schedule is required".into()));
    }
    let tz = parse_timezone(timezone)?;
    let lower = value.to_ascii_lowercase();

    if let Some(rest) = lower.strip_prefix("every ") {
        let seconds = parse_duration(rest)?;
        return Ok(ParsedSchedule {
            kind: ScheduleKind::Interval,
            expression: value.to_string(),
            interval_seconds: Some(seconds),
            once_at: None,
        });
    }
    if let Some(rest) = lower.strip_prefix("in ") {
        let seconds = parse_duration(rest)?;
        return Ok(ParsedSchedule {
            kind: ScheduleKind::Once,
            expression: value.to_string(),
            interval_seconds: None,
            once_at: Some(Utc::now() + Duration::seconds(seconds)),
        });
    }
    if let Some(rest) = value.get(3..).filter(|_| lower.starts_with("at ")) {
        let raw = rest.trim();
        let moment = DateTime::parse_from_rfc3339(raw)
            .map(|value| value.with_timezone(&Utc))
            .or_else(|_| {
                NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M")
                    .map_err(|_| ())
                    .and_then(|naive| {
                        tz.from_local_datetime(&naive)
                            .single()
                            .ok_or(())
                            .map(|value| value.with_timezone(&Utc))
                    })
            })
            .map_err(|_| {
                ScheduleError::Invalid(
                    "one-shot time must be ISO-8601, e.g. 2026-11-01T09:00".into(),
                )
            })?;
        return Ok(ParsedSchedule {
            kind: ScheduleKind::Once,
            expression: value.to_string(),
            interval_seconds: None,
            once_at: Some(moment),
        });
    }

    Schedule::from_str(value).map_err(|_| {
        ScheduleError::Invalid(
            "schedule must be a cron expression, 'every 2h', 'in 30m' or 'at <ISO time>'".into(),
        )
    })?;
    Ok(ParsedSchedule {
        kind: ScheduleKind::Cron,
        expression: value.to_string(),
        interval_seconds: None,
        once_at: None,
    })
}

pub fn next_run(
    parsed: &ParsedSchedule,
    timezone: &str,
    after: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, ScheduleError> {
    match parsed.kind {
        ScheduleKind::Interval => Ok(Some(
            after + Duration::seconds(parsed.interval_seconds.unwrap_or(60)),
        )),
        ScheduleKind::Once => Ok(parsed.once_at.filter(|moment| *moment > after)),
        ScheduleKind::Cron => {
            let tz = parse_timezone(timezone)?;
            let schedule = Schedule::from_str(&parsed.expression)
                .map_err(|_| ScheduleError::Invalid("invalid cron expression".into()))?;
            Ok(schedule
                .after(&after.with_timezone(&tz))
                .next()
                .map(|moment| moment.with_timezone(&Utc)))
        }
    }
}
