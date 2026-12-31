use std::sync::LazyLock;

use anyhow::Result;
use chrono::{DateTime, Days, Utc};
use chrono_tz::Tz;
use regex::Regex;
use serde_json::{Value, json};

use super::TurnProgress;
use super::lifecycle::ToolExecution;
use super::stream::ProviderCall;
use crate::agent::{runtime::AgentRuntime, types::ToolCall};
use crate::db::models::TurnRow;
use crate::services::{redact::Redactor, settings};

static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?x)
        ^(?P<lead>(?:请你|请|麻烦你|麻烦|帮我|给我|以后|今后|从现在起|从今天起|记得|定时|安排|在|设置|设为|
            (?:创建|设置|新建)(?:一个)?(?:定时任务|计划)[，,：:]?|\s)*)
        (?P<reminder>提醒我|通知我)?\s*(?P<zone>北京时间|上海时间|UTC)?\s*
        (?:
            (?P<period>每个?工作日|(?:每)?周一(?:到|至)周五|每天|每日|每晚|每早|
                每个?(?:周|星期|礼拜)[一二三四五六日天]|每个?月的?\s*[0-9０-９零一二两三四五六七八九十]+[号日]|今天|明天|后天|
                (?P<date>[0-9]{4}年[0-9]{1,2}月[0-9]{1,2}[日号]|[0-9]{4}-[0-9]{2}-[0-9]{2}))
            \s*(?P<part>凌晨|清晨|早上|上午|中午|下午|傍晚|晚上|晚)?\s*
            (?P<hour>[0-9０-９零一二两三四五六七八九十]+)\s*
            (?:[:：](?P<mm>[0-9０-９]{2})|[点时](?P<minute>半|一刻|三刻|[0-9０-９零一二两三四五六七八九十]+分?)?钟?)
          | (?P<every>每隔?)?\s*(?P<amount>[0-9０-９零一二两三四五六七八九十]+|半)?\s*个?
            (?P<unit>小时|分钟|秒|天)(?P<after>后|以后)?
        )
        [，,：:\s]*(?P<ask>都?(?:请)?(?:帮我|给我)?)\s*(?P<task>.*)$
    ").expect("chat schedule syntax")
});

static ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:自动|定时|按时|准时)?(?:提醒|通知|告诉|发|核对|核查|检查|查|汇总|总结|整理|盘点|统计|生成|复盘|对账|结算|监测|监控|记录|追踪|跟踪|跟进|更新|同步|收集|搜|备份|汇报|报告|推送|执行|运行|把|读|分析|校验|归档|扫描|列出|拉取|复查|准备|处理)")
        .expect("scheduled action")
});

static UNCLEAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?x)
        [？?。！!；;]|请问|空闲时|只在空闲|请先确认|待确认|不需要|先别|先不要|不想|不必|不要创建|先存|只保存|不运行|别启用|仅保存|仅作示例|翻译成|不再|暂缓|吗$|呢$|是否|怎么|如何|什么|例如|举例|假设|如果|能否|能不能|合适|有必要|
        不要|不用|别再|暂不|先不|暂时不|草稿|暂停|取消|修改定时|删除定时|创建计划|定时任务|不执行|不开启|不启用|
        [0-9０-９一二两三四五六七八九十](?:点|时|[:：][0-9０-９])|每天|每周|每月|每隔|每个工作日|北京时间|时区|当地时间|
        ^(?:[和与、至到或]|半|过|左右|之前|之后|整点|分|的|我会|我在|我们|我有|需要|有个|有一|不|别)|
        ^(?:执行|做|提醒|提醒我|帮我|运行|给我|安排|定时|创建|任务|通知我|帮我执行)$
    ").expect("ambiguous schedule")
});

fn number(text: &str) -> Option<u32> {
    let digit = |ch| {
        "零一二三四五六七八九"
            .chars()
            .position(|d| d == ch)
            .map(|v| v as u32)
    };
    let value: String = text
        .chars()
        .map(|ch| match ch {
            '０'..='９' => char::from(b'0' + (ch as u32 - '０' as u32) as u8),
            '两' => '二',
            _ => ch,
        })
        .collect();
    if let Some((tens, ones)) = value.split_once('十') {
        if tens.chars().count() > 1 || ones.chars().count() > 1 {
            return None;
        }
        return Some(
            digit(tens.chars().next().unwrap_or('一'))? * 10
                + digit(ones.chars().next().unwrap_or('零'))?,
        );
    }
    value.chars().try_fold(0u32, |n, ch| {
        n.checked_mul(10)?
            .checked_add(ch.to_digit(10).or_else(|| digit(ch))?)
    })
}

fn request(input: &str, timezone: &str, now: DateTime<Utc>) -> Option<Value> {
    let text = input.trim().trim_end_matches(['。', '！', '!']);
    if text.contains(['\n', '\r']) || text.len() > 4000 {
        return None;
    }
    let parts = REQUEST.captures(text)?;
    let field = |key: &str| parts.name(key).map(|m| m.as_str()).unwrap_or("");
    let task = field("task").trim();
    let reminder = field("reminder");
    let addressed = ["帮我", "给我", "请", "安排", "创建", "设置", "新建", "麻烦"]
        .iter()
        .any(|word| field("lead").contains(word) || field("ask").contains(word));
    if reminder.is_empty() && !addressed && !ACTION.is_match(task) {
        return None;
    }
    if task.chars().count() < 2
        || UNCLEAR.is_match(task)
        || crate::services::injection::looks_suspicious(task)
    {
        return None;
    }
    let (schedule, zone) = timing(&parts, timezone, now)?;
    Some(
        json!({"action":"create","schedule":schedule,"timezone":zone,"prompt":format!("{reminder}{task}"),"enabled":true}),
    )
}

fn timing(
    parts: &regex::Captures<'_>,
    timezone: &str,
    now: DateTime<Utc>,
) -> Option<(String, String)> {
    let field = |key: &str| parts.name(key).map(|m| m.as_str()).unwrap_or("");
    let zone = match field("zone") {
        "北京时间" | "上海时间" => "Asia/Shanghai",
        "UTC" => "UTC",
        _ => timezone,
    };
    let tz = zone.parse::<Tz>().ok()?;
    let period = field("period");
    let schedule = if period.is_empty() {
        let verb = match (field("every").is_empty(), field("after").is_empty()) {
            (false, true) => "every",
            (true, false) => "in",
            _ => return None,
        };
        let (amount, unit) = match (field("amount"), field("unit")) {
            ("半", "小时") => (30, "分钟"),
            ("", "小时" | "分钟") if verb == "every" => (1, field("unit")),
            ("", _) => return None,
            (value, unit) => (number(value)?, unit),
        };
        let unit = match unit {
            "小时" => "h",
            "分钟" => "m",
            "秒" => "s",
            _ => "d",
        };
        format!("{verb} {amount}{unit}")
    } else {
        let mut h = number(field("hour"))?;
        let part = field("part");
        if h > 23 || (!part.is_empty() && h > 12) {
            return None;
        }
        if h < 12
            && (matches!(part, "下午" | "傍晚" | "晚上" | "晚")
                || period == "每晚"
                || (part == "中午" && h <= 6))
        {
            h += 12;
        } else if h == 12 && (matches!(part, "凌晨" | "晚上" | "晚") || period == "每晚") {
            h = 0;
        }
        let m = match field("minute") {
            "半" => 30,
            "一刻" => 15,
            "三刻" => 45,
            "" => number(field("mm"))?,
            v => number(v.trim_end_matches('分'))?,
        };
        if m > 59 {
            return None;
        }
        match period {
            date if !field("date").is_empty() => {
                let iso = date
                    .trim_end_matches(['日', '号'])
                    .replace(['年', '月'], "-");
                let day = chrono::NaiveDate::parse_from_str(&iso, "%Y-%m-%d").ok()?;
                format!("at {day}T{h:02}:{m:02}")
            }
            "今天" | "明天" | "后天" => {
                let days = match period {
                    "明天" => 1,
                    "后天" => 2,
                    _ => 0,
                };
                let date = now
                    .with_timezone(&tz)
                    .date_naive()
                    .checked_add_days(Days::new(days))?;
                format!("at {date}T{h:02}:{m:02}")
            }
            "每天" | "每日" | "每晚" | "每早" => format!("0 {m} {h} * * *"),
            "每个工作日" | "每工作日" | "周一到周五" | "每周一到周五" | "周一至周五"
            | "每周一至周五" => {
                format!("0 {m} {h} * * MON-FRI")
            }
            value if value.contains('月') => {
                let day = number(
                    value
                        .split_once('月')?
                        .1
                        .trim_start_matches('的')
                        .trim()
                        .trim_end_matches(['号', '日']),
                )?;
                if !(1..=31).contains(&day) {
                    return None;
                }
                format!("0 {m} {h} {day} * *")
            }
            _ => {
                let last = period.chars().last()?;
                let index = "一二三四五六日天".chars().position(|day| day == last)?;
                let day = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN", "SUN"][index];
                format!("0 {m} {h} * * {day}")
            }
        }
    };
    let parsed = crate::services::schedules::parse_schedule(&schedule, zone).ok()?;
    crate::services::schedules::next_run(&parsed, zone, now).ok()??;
    Some((schedule, zone.to_owned()))
}

static CHANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?x)
        ^(?:请你|请|麻烦你|麻烦|帮我|给我|先|把|将|\s)*
        (?P<before>暂停|恢复|重新启用|启用|取消|删除|以后(?:不用|不要|不)再?(?:执行|运行|提醒)(?:我)?)?\s*
        (?P<target>(?:刚才|刚刚|刚|上一个|上一条|这个|这条|这项|该|那个|那条|那项)(?:创建|新建|设置|安排|修改|暂停|改过)?的?(?:这个|那个)?(?:定时)?(?:任务|计划|提醒)?|(?:定时)?任务|它|「[^」]+」|“[^”]+”)?
        \s*(?:的?(?:执行|运行)?时间)?\s*(?:先)?
        (?:(?P<after>暂停|恢复|重新启用|启用|取消|删除|以后(?:不用|不要|不)再?(?:执行|运行|提醒)(?:我)?)(?:一下|掉)?
          |(?:修改为|修改成|改为|改成|调整为|调整到|改到|换成)\s*(?P<when>.+?))?
        (?:吧|一下|了)?(?P<keep>[，,]\s*保留(?:历史|运行|历史运行)?记录)?$").expect("chat job change")
});

#[derive(Debug, PartialEq)]
struct Change<'a> {
    action: &'static str,
    name: Option<&'a str>,
    time: Option<&'a str>,
    explicit: bool,
}

fn change(input: &str) -> Option<Change<'_>> {
    let input = input.trim().trim_end_matches(['。', '！', '!']);
    if input.len() > 512 || input.contains(['\n', '\r', '？', '?']) {
        return None;
    }
    let parts = CHANGE.captures(input)?;
    let target = parts.name("target").map(|m| m.as_str());
    let name = target
        .filter(|s| s.starts_with(['「', '“']))
        .map(|s| s.trim_matches(['「', '」', '“', '”']).trim());
    let time = parts.name("when").map(|m| m.as_str());
    let action = match (parts.name("before"), parts.name("after"), time) {
        (None, None, Some(_)) => "update",
        (Some(v), None, None) | (None, Some(v), None) => match v.as_str() {
            "暂停" | "取消" => "pause",
            "恢复" | "启用" | "重新启用" => "resume",
            v if v.starts_with("以后") => "pause",
            "删除" if parts.name("keep").is_some() => "pause",
            "删除" => "remove",
            _ => return None,
        },
        _ => return None,
    };
    Some(Change {
        action,
        name,
        time,
        explicit: target.is_some(),
    })
}

fn changed_timing(input: &str, zone: &str, now: DateTime<Utc>) -> Option<(String, String)> {
    let parts = REQUEST.captures(input.trim())?;
    if !parts.name("lead")?.as_str().is_empty()
        || parts.name("reminder").is_some()
        || !parts.name("ask")?.as_str().is_empty()
        || !matches!(
            parts.name("task")?.as_str().trim(),
            "" | "执行" | "运行" | "开始执行"
        )
    {
        return None;
    }
    timing(&parts, zone, now)
}

enum Requested {
    Tool(Value),
    Reply(String),
}

impl AgentRuntime {
    async fn change_job(&self, turn: &TurnRow, change: Change<'_>) -> Result<Option<Requested>> {
        use crate::services::jobs;
        let in_chat = |j: &jobs::JobRow| {
            j.user_id == turn.user_id
                && j.bot_id == turn.bot_id
                && j.conversation_id.as_deref() == Some(&turn.conversation_id)
                && j.command.is_none()
        };
        let target = if let Some(name) = change.name {
            let mut found = jobs::list_jobs(&self.db, &turn.user_id)
                .await?
                .into_iter()
                .filter(in_chat)
                .filter(|j| j.name == name);
            let first = found.next();
            if found.next().is_some() {
                return Ok(Some(Requested::Reply(
                    "这段对话里有多条同名任务，请补充当前的执行时间。".into(),
                )));
            }
            first
        } else {
            let ids = crate::db::jobs::previous_chat_targets(&self.db, turn).await?;
            match ids.as_slice() {
                [id] => jobs::get_job(&self.db, id).await?.filter(in_chat),
                [] if !change.explicit => return Ok(None),
                _ => {
                    return Ok(Some(Requested::Reply(
                        "你指的是哪条定时任务？请带上任务名称，例如“暂停「核对项目进度」”。".into(),
                    )));
                }
            }
        };
        let Some(job) = target else {
            return Ok(Some(Requested::Reply(
                "这段对话中没有找到对应的定时任务，请核对任务名称。".into(),
            )));
        };
        let mut args = json!({"action":change.action, "job_id": job.id});
        if let Some(when) = change.time {
            let Some((schedule, zone)) = changed_timing(when, &job.timezone, Utc::now()) else {
                return Ok(None);
            };
            args["schedule"] = Value::String(schedule);
            args["timezone"] = Value::String(zone);
        }
        Ok(Some(Requested::Tool(args)))
    }

    pub(super) async fn requested_job(
        &self,
        turn: &TurnRow,
        text: &str,
        timezone: &str,
    ) -> Result<Option<ProviderCall>> {
        let requested = if let Some(change) = change(text) {
            let Some(requested) = self.change_job(turn, change).await? else {
                return Ok(None);
            };
            requested
        } else if let Some(create) = request(text, timezone, Utc::now()) {
            Requested::Tool(create)
        } else {
            return Ok(None);
        };
        let guard = Redactor::load(&self.db, &self.config, &turn.user_id)
            .await
            .map_err(anyhow::Error::msg)?;
        if guard.plain(text) != text {
            return Ok(None);
        }
        let message_id = uuid::Uuid::new_v4().simple().to_string();
        let message_seq = self.begin_assistant_draft(turn, &message_id).await?;
        let (text, calls) = match requested {
            Requested::Reply(message) => (message, vec![]),
            Requested::Tool(arguments) => (
                String::new(),
                vec![ToolCall {
                    id: uuid::Uuid::new_v4().simple().to_string(),
                    name: "cronjob".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                }],
            ),
        };
        Ok(Some(ProviderCall {
            message_id,
            message_seq,
            text,
            reasoning: vec![],
            calls,
        }))
    }

    pub(super) async fn run_requested_job(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
        progress: &mut TurnProgress,
    ) -> Result<()> {
        if self.cancel_if_requested(turn).await? {
            return Ok(());
        }
        let execution = self.perform_call(turn, call, None).await;
        self.finish_requested_job(turn, execution, progress).await
    }

    pub(super) async fn finish_requested_job(
        &self,
        turn: &TurnRow,
        execution: ToolExecution,
        progress: &mut TurnProgress,
    ) -> Result<()> {
        let result = serde_json::from_str::<Value>(&execution.result).unwrap_or_default();
        let action = execution.call.arguments["action"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let failed = execution.is_error;
        let name = result["name"]
            .as_str()
            .map(|s| format!("「{s}」"))
            .unwrap_or_else(|| "定时任务".to_owned());
        self.finish_call(turn, execution, progress).await?;
        let done = match action.as_str() {
            "update" => format!("已修改{name}的执行时间。"),
            "resume" => format!("已恢复{name}。"),
            _ => "定时任务已启用。".to_string(),
        };
        let message = if failed {
            "操作未完成，请核对任务状态和权限后重试。".to_string()
        } else if result["deleted"] == true {
            "已删除这条定时任务及其运行记录。".to_string()
        } else if result["enabled"] == false && action == "pause" {
            format!("已暂停{name}。")
        } else if result["enabled"] == false && action == "update" {
            format!("{done}任务仍处于暂停状态。")
        } else if result["enabled"] != true {
            "未能确认操作结果，请重新查询任务状态。".to_string()
        } else if !self.config.scheduler_enabled
            || settings::scheduler_paused(&self.db, &turn.user_id).await?
        {
            format!("{done}当前调度已暂停，恢复后按计划运行。")
        } else if let (Some(next), Some(zone)) = (
            result["next_run_at"]
                .as_str()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok()),
            result["timezone"]
                .as_str()
                .and_then(|s| s.parse::<Tz>().ok()),
        ) {
            let local = next.with_timezone(&zone);
            let zone_name = if zone == chrono_tz::Asia::Shanghai {
                "北京时间"
            } else {
                zone.name()
            };
            format!(
                "{done}下次执行时间为 {}（{zone_name}）。",
                local.format(
                    if result["schedule"]
                        .as_str()
                        .is_some_and(|s| s.ends_with('s'))
                    {
                        "%Y年%-m月%-d日 %H:%M:%S"
                    } else {
                        "%Y年%-m月%-d日 %H:%M"
                    }
                )
            )
        } else {
            done
        };
        self.add_message(turn, "assistant", &message, vec![], None, None)
            .await?;
        self.complete(turn).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<Value> {
        let now = "2026-12-31T07:30:00Z".parse().unwrap();
        request(text, "Asia/Shanghai", now)
    }

    #[test]
    fn device_and_explicit_timezones() {
        let now = "2026-12-31T19:30:00Z".parse().unwrap();
        let local = request("明天上午九点提醒我开会", "America/New_York", now).unwrap();
        assert_eq!(local["schedule"], "at 2027-01-01T09:00");
        let china = request("北京时间明天上午九点提醒我开会", "America/New_York", now).unwrap();
        assert_eq!(china["schedule"], "at 2027-01-02T09:00");
        assert_eq!(china["timezone"], "Asia/Shanghai");
    }

    #[test]
    fn change_targets_and_precise_timing() {
        let now = "2026-12-31T07:30:00Z".parse().unwrap();
        let update = change("把刚才的任务改成每周一上午9点").unwrap();
        assert_eq!(update.action, "update");
        assert_eq!(
            changed_timing(update.time.unwrap(), "America/New_York", now),
            Some(("0 0 9 * * MON".into(), "America/New_York".into()))
        );
        assert_eq!(
            changed_timing("北京时间每周一上午9点执行", "America/New_York", now),
            Some(("0 0 9 * * MON".into(), "Asia/Shanghai".into()))
        );
        for (text, action) in [
            ("暂停", "pause"),
            ("恢复这个任务", "resume"),
            ("暂停这条定时任务", "pause"),
            ("取消", "pause"),
            ("取消这个任务", "pause"),
            ("取消任务", "pause"),
            ("取消这个任务，保留历史记录", "pause"),
            ("这项任务以后不执行了", "pause"),
            ("以后不执行了", "pause"),
            ("以后不要再执行这个任务了", "pause"),
            ("删除这个任务", "remove"),
            ("删除这个任务，保留历史记录", "pause"),
            ("把刚刚创建的任务暂停一下", "pause"),
            ("把它改成每周一上午9点", "update"),
            ("取消刚才的任务", "pause"),
        ] {
            assert_eq!(change(text).unwrap().action, action, "{text}");
        }
        assert_eq!(change("暂停「检查库存」").unwrap().name, Some("检查库存"));
        for text in [
            "取消这个任务吗？",
            "不要暂停这个任务",
            "不要取消这个任务",
            "以后不执行了吗",
            "取消这个任务的提醒",
            "如果取消这个任务会怎样",
            "取消这个任务的下一次执行",
            "请介绍怎么恢复这个任务",
            "暂停所有任务",
        ] {
            assert!(change(text).is_none(), "{text}");
        }
        for when in [
            "每周一",
            "明天上午",
            "每周一上午9点和周五下午3点",
            "每周一上午9点核对库存",
            "每周一上午9点可以吗",
        ] {
            assert!(changed_timing(when, "UTC", now).is_none(), "{when}");
        }
    }

    #[test]
    fn explicit_chat_times_and_actions() {
        for (text, schedule, prompt) in [
            (
                "以后每周五上午 9 点帮我核对项目进度",
                "0 0 9 * * FRI",
                "核对项目进度",
            ),
            ("以后每周五上午9点核对更新", "0 0 9 * * FRI", "核对更新"),
            (
                "请每个工作日18：２０发来报告",
                "0 20 18 * * MON-FRI",
                "发来报告",
            ),
            (
                "每个星期三下午3点10分检查库存",
                "0 10 15 * * WED",
                "检查库存",
            ),
            ("每天早上九点半核对数据", "0 30 9 * * *", "核对数据"),
            ("每天下午两点一刻汇总进度", "0 15 14 * * *", "汇总进度"),
            (
                "每日凌晨十二点零五分提醒我休息",
                "0 5 0 * * *",
                "提醒我休息",
            ),
            ("每周一到周五上午八点对账", "0 0 8 * * MON-FRI", "对账"),
            ("每周天晚上八点三刻汇报进展", "0 45 20 * * SUN", "汇报进展"),
            ("每月31日8点结算", "0 0 8 31 * *", "结算"),
            ("请每个月的十五号晚上六点半汇总", "0 30 18 15 * *", "汇总"),
            ("每隔两个小时提醒我喝水", "every 2h", "提醒我喝水"),
            (
                "请你提醒我每周五上午九点核对更新",
                "0 0 9 * * FRI",
                "提醒我核对更新",
            ),
            (
                "2027年1月8号下午3点检查库存",
                "at 2027-01-08T15:00",
                "检查库存",
            ),
            (
                "2027-01-08 09:00 核对更新",
                "at 2027-01-08T09:00",
                "核对更新",
            ),
            ("半小时后提醒我出发", "in 30m", "提醒我出发"),
            (
                "明天上午九点提醒我开会",
                "at 2027-01-01T09:00",
                "提醒我开会",
            ),
        ] {
            let result = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(result["schedule"], schedule, "{text}");
            assert_eq!(result["prompt"], prompt, "{text}");
            assert_eq!(result["enabled"], true);
        }
    }

    #[test]
    fn no_side_effect_for_ambiguous_negative_or_quoted_messages() {
        for text in [
            "帮我定期核对项目进度",
            "每天检查库存",
            "请你每天帮我核对更新",
            "2027年2月30日上午9点核对更新",
            "每月月底对账",
            "每周复盘",
            "每周一和周三核对",
            "每月32日提醒",
            "每天25点发",
            "每天九点和下午三点各一次",
            "每天9:72执行",
            "今天9点检查更新",
            "以后每周五上午9点",
            "以后每周五上午9点执行",
            "明天上午9点我有个会",
            "每天9点我在看书",
            "请翻译：每周五9点检查库存",
            "> 每周五9点检查库存",
            "以后每周五上午9点检查库存，先别启用",
            "每天9点检查库存可以吗？",
            "每天9点提醒我喝水，先不创建",
            "每天9点不要提醒我",
            "每周五9点核对\n仅供示例",
            "明天早上9点有什么安排",
            "帮我每周五检查库存",
        ] {
            assert!(parse(text).is_none(), "{text}");
        }
    }
}
