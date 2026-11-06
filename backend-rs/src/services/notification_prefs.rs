//! Per-user notification preferences.
//!
//! Everything here is stored in `user_settings`, so a user can mute a whole
//! class of notifications, move pushes into quiet hours, or cap how many
//! pushes a day may produce without touching server-wide configuration.
//!
//! Muting drops the notification before it is recorded, quiet hours and the
//! daily cap only suppress the push — the inbox entry stays, so nothing is
//! lost and the console still shows what happened.

use chrono::{DateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::services::settings::{raw_user_settings, setting_truthy};

#[derive(Debug, Clone)]
pub struct Prefs {
    pub push_enabled: bool,
    pub muted: Vec<String>,
    pub quiet_start: Option<(u32, u32)>,
    pub quiet_end: Option<(u32, u32)>,
    pub timezone: Tz,
    /// 0 means "no cap".
    pub daily_limit: i64,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            push_enabled: true,
            muted: Vec::new(),
            quiet_start: None,
            quiet_end: None,
            timezone: Tz::UTC,
            daily_limit: 0,
        }
    }
}

/// 通知偏好的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct NotificationPrefsView {
    pub push_enabled: bool,
    /// 被静音的通知类型。
    pub muted_types: Vec<String>,
    /// `HH:MM`，未设置时为 null。
    pub quiet_hours_start: Option<String>,
    pub quiet_hours_end: Option<String>,
    pub timezone: String,
    pub daily_limit: i64,
}

impl Prefs {
    /// `*` mutes everything; otherwise the type must match exactly.
    pub fn is_muted(&self, kind: &str) -> bool {
        self.muted
            .iter()
            .any(|entry| entry == "*" || entry.eq_ignore_ascii_case(kind))
    }

    /// Is `now` inside the quiet window? Windows may wrap past midnight.
    pub fn in_quiet_hours(&self, now: DateTime<Utc>) -> bool {
        let (Some((start_h, start_m)), Some((end_h, end_m))) = (self.quiet_start, self.quiet_end)
        else {
            return false;
        };
        let local = now.with_timezone(&self.timezone);
        let minutes = local.format("%H").to_string().parse::<u32>().unwrap_or(0) * 60
            + local.format("%M").to_string().parse::<u32>().unwrap_or(0);
        let start = start_h * 60 + start_m;
        let end = end_h * 60 + end_m;
        if start == end {
            return false;
        }
        if start < end {
            (start..end).contains(&minutes)
        } else {
            minutes >= start || minutes < end
        }
    }

    pub fn view(&self) -> NotificationPrefsView {
        NotificationPrefsView {
            push_enabled: self.push_enabled,
            muted_types: self.muted.clone(),
            quiet_hours_start: self.quiet_start.map(|(h, m)| format!("{h:02}:{m:02}")),
            quiet_hours_end: self.quiet_end.map(|(h, m)| format!("{h:02}:{m:02}")),
            timezone: self.timezone.name().to_string(),
            daily_limit: self.daily_limit,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "push_enabled": self.push_enabled,
            "muted_types": self.muted,
            "quiet_hours_start": self.quiet_start.map(|(h, m)| format!("{h:02}:{m:02}")),
            "quiet_hours_end": self.quiet_end.map(|(h, m)| format!("{h:02}:{m:02}")),
            "timezone": self.timezone.name(),
            "daily_limit": self.daily_limit,
        })
    }
}

pub async fn load(db: &SqlitePool, user_id: &str) -> Result<Prefs, sqlx::Error> {
    let raw = raw_user_settings(db, user_id).await?;
    Ok(from_settings(&raw))
}

pub fn from_settings(raw: &std::collections::HashMap<String, String>) -> Prefs {
    let mut prefs = Prefs::default();
    if let Some(value) = raw.get("notify_push_enabled") {
        prefs.push_enabled = setting_truthy(value) || value.trim().is_empty();
    }
    if let Some(value) = raw.get("notify_muted_types") {
        prefs.muted = parse_list(value);
    }
    prefs.quiet_start = raw
        .get("notify_quiet_hours_start")
        .and_then(|value| parse_clock(value));
    prefs.quiet_end = raw
        .get("notify_quiet_hours_end")
        .and_then(|value| parse_clock(value));
    if prefs.quiet_start.is_none() || prefs.quiet_end.is_none() {
        prefs.quiet_start = None;
        prefs.quiet_end = None;
    }
    if let Some(value) = raw.get("notify_timezone") {
        if let Ok(tz) = value.trim().parse::<Tz>() {
            prefs.timezone = tz;
        }
    }
    if let Some(value) = raw.get("notify_daily_limit") {
        prefs.daily_limit = value.trim().parse::<i64>().unwrap_or(0).max(0);
    }
    prefs
}

/// Accept a JSON array or a comma separated list.
fn parse_list(value: &str) -> Vec<String> {
    let value = value.trim();
    if value.is_empty() {
        return Vec::new();
    }
    if let Ok(items) = serde_json::from_str::<Vec<String>>(value) {
        return items
            .into_iter()
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect();
    }
    value
        .split(',')
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn parse_clock(value: &str) -> Option<(u32, u32)> {
    let (hour, minute) = value.trim().split_once(':')?;
    let hour = hour.parse::<u32>().ok()?;
    let minute = minute.parse::<u32>().ok()?;
    (hour < 24 && minute < 60).then_some((hour, minute))
}

/// Would a push for `kind` be delivered right now?
///
/// Approvals are deliberately not routed through here: an approval is
/// time-critical and expires, so quiet hours must not hide it.
pub async fn push_allowed(db: &SqlitePool, user_id: &str, kind: &str) -> bool {
    let Ok(prefs) = load(db, user_id).await else {
        return true;
    };
    if !prefs.push_enabled || prefs.is_muted(kind) {
        return false;
    }
    let now = Utc::now();
    if prefs.in_quiet_hours(now) {
        return false;
    }
    if prefs.daily_limit <= 0 {
        return true;
    }
    let start = day_start(prefs.timezone, now);
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notifications WHERE user_id = ? AND created_at >= ?",
    )
    .bind(user_id)
    .bind(start)
    .fetch_one(db)
    .await
    .unwrap_or(0);
    count <= prefs.daily_limit
}

/// Start of the user's local day as an ISO-8601 UTC timestamp, matching the
/// format `now_iso()` writes.
fn day_start(tz: Tz, now: DateTime<Utc>) -> String {
    let local = now.with_timezone(&tz);
    let midnight = local
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap_or_else(|| local.naive_local());
    match tz.from_local_datetime(&midnight) {
        chrono::LocalResult::Single(value) => value
            .with_timezone(&Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        _ => now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn settings(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn quiet_hours_can_wrap_past_midnight() {
        let prefs = from_settings(&settings(&[
            ("notify_quiet_hours_start", "22:30"),
            ("notify_quiet_hours_end", "07:00"),
        ]));
        let inside = Utc.with_ymd_and_hms(2026, 1, 1, 23, 0, 0).unwrap();
        let outside = Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap();
        assert!(prefs.in_quiet_hours(inside));
        assert!(!prefs.in_quiet_hours(outside));
    }

    #[test]
    fn muted_types_accept_star_and_lists() {
        let prefs = from_settings(&settings(&[("notify_muted_types", "turn.completed,*")]));
        assert!(prefs.is_muted("anything"));
        let prefs = from_settings(&settings(&[(
            "notify_muted_types",
            r#"["turn.completed"]"#,
        )]));
        assert!(prefs.is_muted("turn.completed"));
        assert!(!prefs.is_muted("turn.failed"));
    }

    #[test]
    fn incomplete_quiet_window_is_ignored() {
        let prefs = from_settings(&settings(&[("notify_quiet_hours_start", "22:00")]));
        assert!(prefs.quiet_start.is_none());
        assert!(prefs.quiet_end.is_none());
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 23, 0, 0).unwrap();
        assert!(!prefs.in_quiet_hours(now));
    }
}
