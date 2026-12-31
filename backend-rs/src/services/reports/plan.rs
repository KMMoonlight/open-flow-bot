use super::*;
use crate::services::{notification_prefs, schedules::parse_timezone};
use chrono::{Datelike, Duration, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Tz;

#[derive(Serialize, ts_rs::TS)]
pub struct SchedulePreview {
    pub start: String,
    pub next: String,
}
#[derive(Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct PlanChange {
    pub action: String,
    pub id: Option<String>,
    pub revision: Option<i64>,
    pub schedule: Option<ReportSchedule>,
}
struct Calendar {
    tz: Tz,
    weekday: u32,
    time: NaiveTime,
}
impl Calendar {
    fn new(s: &ReportSchedule) -> ApiResult<Self> {
        let tz = parse_timezone(&s.timezone).map_err(|_| bad("请选择时区，例如 Asia/Shanghai"))?;
        let time =
            NaiveTime::parse_from_str(&s.time, "%H:%M").map_err(|_| bad("请选择触发时间"))?;
        if !(1..=7).contains(&s.weekday)
            || s.template.matches("{{changes}}").count() != 1
            || s.template.chars().count() > 2000
        {
            return Err(bad("请选择星期，并在模板中保留一处 {{changes}}"));
        }
        Ok(Self {
            tz,
            weekday: s.weekday,
            time,
        })
    }
    fn moment(&self, date: NaiveDate) -> ApiResult<DateTime<Utc>> {
        (0..=180)
            .find_map(|minute| {
                self.tz
                    .from_local_datetime(&(date.and_time(self.time) + Duration::minutes(minute)))
                    .earliest()
            })
            .map(|t| t.with_timezone(&Utc))
            .ok_or_else(|| bad("请调整时区和触发时间"))
    }
    fn bounds(&self, now: DateTime<Utc>) -> ApiResult<(DateTime<Utc>, DateTime<Utc>)> {
        let today = now.with_timezone(&self.tz).date_naive();
        let diff = (today.weekday().number_from_monday() + 7 - self.weekday) % 7;
        let mut from = today - Duration::days(diff as i64);
        if self.moment(from)? > now {
            from -= Duration::days(7)
        }
        Ok((self.moment(from)?, self.moment(from + Duration::days(7))?))
    }
}

impl Context {
    pub async fn preview(
        &self,
        u: &str,
        s: &ReportSchedule,
        id: Option<&str>,
    ) -> ApiResult<SchedulePreview> {
        self.enabled(u)?;
        pair(&mut *self.db.acquire().await?, u, &s.source, &s.target).await?;
        let cal = Calendar::new(s)?;
        let (start, next) = if let Some(pid) = id {
            let plan: ReportPlan = store::get(&mut *self.db.acquire().await?, u, pid).await?;
            if plan.schedule.source != s.source {
                return Err(store::changed());
            }
            let start = at(&plan.start)?;
            (start, cal.bounds(start)?.1)
        } else {
            cal.bounds(Utc::now())?
        };
        Ok(SchedulePreview {
            start: iso(start),
            next: iso(next),
        })
    }
    pub async fn plan(&self, d: &Device, c: PlanChange) -> ApiResult<ReportPlan> {
        let u = &d.user_id;
        if c.action != "pause" {
            self.enabled(u)?;
        }
        if matches!(c.action.as_str(), "trial" | "retry" | "combine") {
            return self
                .collect(
                    u,
                    Some(&d.id),
                    c.id.as_deref().ok_or_else(store::missing)?,
                    c.revision.ok_or_else(store::changed)?,
                    &c.action,
                )
                .await;
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let mut p = if let Some(pid) = c.id {
            let p: ReportPlan = store::get(&mut tx, u, &pid).await?;
            if Some(p.revision) != c.revision || p.state == "collecting" && c.action != "pause" {
                return Err(store::changed());
            }
            p
        } else {
            if c.action != "create" {
                return Err(store::missing());
            }
            let s = c.schedule.clone().ok_or_else(store::missing)?;
            let (start, next) = Calendar::new(&s)?.bounds(Utc::now())?;
            ReportPlan {
                id: id(),
                revision: 0,
                state: "ready".into(),
                detail: String::new(),
                schedule: s,
                start: iso(start),
                next: iso(next),
                read_to: None,
                delivered_to: None,
                catch_up: None,
            }
        };
        p.detail.clear();
        match c.action.as_str() {
            "create" if p.revision == 0 => {}
            "update" => {
                let s = c.schedule.ok_or_else(store::missing)?;
                if s.source != p.schedule.source {
                    return Err(bad("切换仓库时请新建周报"));
                }
                let cal = Calendar::new(&s)?;
                if (s.time.as_str(), s.timezone.as_str(), s.weekday)
                    != (
                        p.schedule.time.as_str(),
                        p.schedule.timezone.as_str(),
                        p.schedule.weekday,
                    )
                {
                    let (_, next) = cal.bounds(at(&p.start)?)?;
                    p.next = iso(next);
                }
                p.schedule = s;
                if p.state != "paused" {
                    p.state = "ready".into();
                }
                p.catch_up = None;
            }
            "pause" => {
                p.state = "paused".into();
            }
            "resume" if p.state == "paused" => {
                p.state = "ready".into();
                p.catch_up = None;
            }
            _ => return Err(store::changed()),
        }
        if c.action != "pause" {
            pair(&mut tx, u, &p.schedule.source, &p.schedule.target).await?;
        }
        p.revision += 1;
        store::save(&mut tx, u, &p).await?;
        log(&mut tx, u, Some(&d.id), &p.id, &c.action, p.revision).await?;
        tx.commit().await?;
        Ok(p)
    }
    pub(super) async fn collect(
        &self,
        u: &str,
        device: Option<&str>,
        pid: &str,
        revision: i64,
        action: &str,
    ) -> ApiResult<ReportPlan> {
        self.enabled(u)?;
        let trial = action == "trial";
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let mut p: ReportPlan = store::get(&mut tx, u, pid).await?;
        if revision != p.revision || p.state == "collecting" {
            return Err(store::changed());
        }
        let now = Utc::now();
        let start = at(&p.start)?;
        let next = at(&p.next)?;
        let calendar = Calendar::new(&p.schedule)?;
        let (latest, _) = calendar.bounds(now)?;
        let mut end = next;
        if trial {
            end = end.min(now);
        } else if action == "combine" && p.state == "catchup" {
            end = at(p.catch_up.as_deref().ok_or_else(store::changed)?)?;
        } else {
            if !((action == "scheduled" && p.state == "ready")
                || (action == "retry" && p.state == "failed"))
                || next > now
            {
                return Err(store::changed());
            }
            if latest > next {
                p.state = "catchup".into();
                p.catch_up = Some(iso(latest));
                p.detail = "多个周期待处理，请核对合并区间".into();
                p.revision += 1;
                store::save(&mut tx, u, &p).await?;
                tx.commit().await?;
                return Ok(p);
            }
        }
        if end <= start || end > now {
            return Err(bad("请核对本次统计区间"));
        }
        let (source, target) = match pair(&mut tx, u, &p.schedule.source, &p.schedule.target).await
        {
            Ok(v) => v,
            Err(e) => {
                if !trial {
                    p.state = "failed".into();
                    p.revision += 1;
                    p.detail = "请核对周报连接和 Bot 授权".into();
                    store::save(&mut tx, u, &p).await?;
                    tx.commit().await?;
                }
                return Err(e);
            }
        };
        if !trial {
            p.state = "collecting".into();
            p.detail.clear();
            p.revision += 1;
            store::save(&mut tx, u, &p).await?;
        }
        tx.commit().await?;
        let collected = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            github::collect(self, u, &source, start, end),
        )
        .await
        .unwrap_or_else(|_| {
            Err(ApiError::ServiceUnavailable(
                "读取超时，可重新生成草稿".into(),
            ))
        });
        let prefs = notification_prefs::load(&self.db, u).await?;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let current: ReportPlan = store::get(&mut tx, u, pid).await?;
        if current.revision != p.revision {
            return Err(store::changed());
        }
        p.delivered_to = current.delivered_to;
        let checks = pair(&mut tx, u, &source.id, &target.id).await;
        let result = checks.and_then(|(a, b)| {
            if a.revision != source.revision || b.revision != target.revision {
                Err(store::changed())
            } else {
                collected
            }
        });
        let pulls = match result {
            Ok(pulls) => pulls,
            Err(e) => {
                if !trial {
                    p.revision += 1;
                    p.state = "failed".into();
                    p.detail = e.to_string();
                    store::save(&mut tx, u, &p).await?;
                    log(&mut tx, u, device, pid, "collection_failed", p.revision).await?;
                    tx.commit().await?;
                }
                return Err(e);
            }
        };
        let body = render(&p, &source, &pulls, start, end)?;
        let silent = !trial && pulls.is_empty() && !p.schedule.notify_empty;
        let draft = ReportDraft {
            chat: None,
            files: vec![],
            digest: None,
            id: id(),
            plan: pid.to_owned(),
            revision: 1,
            state: if silent { "silent" } else { "draft" }.into(),
            trial,
            repo: source.scope.clone(),
            source: source.id,
            target: target.id,
            start: iso(start),
            end: iso(end),
            checked_at: db::now_iso(),
            body,
            pulls,
            source_revision: source.revision,
            target_revision: target.revision,
            confirmed_by: None,
            confirmed_at: None,
            approved_version: None,
            receipt: None,
            delivery_key: None,
            detail: String::new(),
        };
        store::save(&mut tx, u, &draft).await?;
        if !trial {
            p.revision += 1;
            p.state = "ready".into();
            p.start = draft.end.clone();
            p.next = iso(calendar.bounds(end)?.1);
            p.read_to = Some(draft.end.clone());
            p.catch_up = None;
            store::save(&mut tx, u, &p).await?;
            if !silent && !prefs.is_muted("weekly.draft") {
                db::notifications::create(
                    &mut *tx,
                    db::notifications::NotificationWrite {
                        id: &id(),
                        user_id: u,
                        bot_id: Some(&source.bot_id),
                        kind: "weekly.draft",
                        title: "周报草稿已就绪",
                        body: "查看来源和目标群",
                        data_json: &serde_json::json!({"draft_id":draft.id}).to_string(),
                        created_at: &db::now_iso(),
                    },
                )
                .await?;
            }
        }
        log(&mut tx, u, device, &draft.id, action, draft.revision).await?;
        tx.commit().await?;
        Ok(p)
    }
}
pub(super) fn render(
    p: &ReportPlan,
    source: &ReportLink,
    pulls: &[PullSource],
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> ApiResult<String> {
    let tz = Calendar::new(&p.schedule)?.tz;
    let date = |t: DateTime<Utc>| t.with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string();
    let changes = if pulls.is_empty() {
        "本期已合并 0 条".to_owned()
    } else {
        pulls
            .iter()
            .map(|item| format!("• #{} {} {}", item.number, item.title, item.url))
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(p.schedule
        .template
        .replace("{{repo}}", &source.scope)
        .replace("{{start}}", &date(start))
        .replace("{{end}}", &date(end))
        .replace("{{changes}}", &changes))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_uses_local_week_and_picks_one_occurrence() {
        let cal = Calendar {
            tz: "America/New_York".parse().unwrap(),
            weekday: 7,
            time: NaiveTime::from_hms_opt(2, 30, 0).unwrap(),
        };
        let (_, next) = cal.bounds(at("2026-03-06T00:00:00Z").unwrap()).unwrap();
        assert_eq!(iso(next), "2026-03-08T07:00:00.000Z");
        let cal = Calendar {
            time: NaiveTime::from_hms_opt(1, 30, 0).unwrap(),
            ..cal
        };
        let (prev, next) = cal.bounds(at("2026-11-01T06:13:00Z").unwrap()).unwrap();
        assert_eq!(iso(prev), "2026-11-01T05:30:00.000Z");
        assert_eq!(iso(next), "2026-11-08T06:30:00.000Z");
    }
}
