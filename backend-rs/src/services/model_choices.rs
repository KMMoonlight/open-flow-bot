use crate::{
    agent::turn::TurnPlan,
    db::{self, model_choices as store},
    services::{
        conversation_queue::{Input, QueueError},
        model_budget::Policy,
        settings,
    },
    state::AppState,
};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use ts_rs::TS;

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelChoice {
    pub provider: String,
    pub model: String,
    pub effort: Option<String>,
}

#[derive(Serialize, TS)]
pub struct ModelMenu {
    pub follow: Option<ModelChoice>,
    pub options: Vec<ModelChoice>,
    pub selected: Option<ModelChoice>,
    pub daily_tokens: i64,
    pub used_tokens: i64,
    pub daily_micros: i64,
    pub used_micros: i64,
    pub dynamic_items: Vec<String>,
}

impl ModelMenu {
    pub fn check(&self, chosen: &ModelChoice) -> bool {
        self.options.iter().any(|v| {
            v.provider == chosen.provider
                && v.model == chosen.model
                && matches!(
                    (v.effort.as_deref(), chosen.effort.as_deref()),
                    (Some(_), Some("low" | "medium" | "high")) | (None, None)
                )
        })
    }
    pub fn budget_blocked(&self, text: &str) -> bool {
        (self.daily_tokens > 0 && self.used_tokens >= self.daily_tokens)
            || (self.daily_micros > 0
                && Policy::read()
                    .is_ok_and(|p| self.daily_micros - self.used_micros < p.minimum(text)))
    }
}

pub async fn menu(
    s: &AppState,
    db: &mut SqliteConnection,
    user: &str,
    bot: &str,
    conversation: Option<&str>,
) -> Result<ModelMenu, QueueError> {
    let row = db::bots::get_bot(&mut *db, bot).await?;
    if !bot.is_empty()
        && !row
            .as_ref()
            .is_some_and(|r| r.user_id == user && r.archived_at.is_none())
    {
        return Err(QueueError::Missing);
    }
    let mut raw = db::settings::all_global(&mut *db).await?;
    raw.extend(db::settings::all_for_user(&mut *db, user).await?);
    let layers = settings::layers(settings::UserSettings::from_raw(raw), row);
    let (provider, model) = TurnPlan::bot_route(&s.runtime, &layers, None, None);
    let profiles = db::model_profiles::list(&mut *db).await?;
    let providers = &s.runtime.providers;
    let mut options = Vec::<ModelChoice>::new();
    let mut add = |p: &str, m: &str| {
        if (p == "mock" && provider != "mock")
            || !providers.is_available(p)
            || m.is_empty()
            || (m == "mock-1" && p != "mock")
            || options.iter().any(|c| c.provider == p && c.model == m)
        {
            return;
        }
        let effort = profiles
            .iter()
            .find(|c| c.provider == p && c.model == m)
            .and_then(|c| c.reasoning_effort.clone());
        options.push(ModelChoice {
            provider: p.into(),
            model: m.into(),
            effort,
        });
    };
    if let Some(m) = model.as_deref() {
        add(&provider, m);
    }
    for name in providers.names() {
        if let Some(m) = providers.default_model(&name) {
            add(&name, &m);
        }
    }
    for p in &profiles {
        add(&p.provider, &p.model);
    }
    let follow = options
        .iter()
        .find(|c| c.provider == provider && Some(&c.model) == model.as_ref())
        .cloned();
    let mut dynamic_items = vec![];
    let selected = if let Some(id) = conversation {
        dynamic_items = db::queue::pending(db, id)
            .await?
            .into_iter()
            .filter(|r| r.model_choice.is_none())
            .map(|r| r.id)
            .collect();
        store::preference(db, id).await?
    } else {
        None
    };
    let daily_tokens = layers.merged.daily_token_budget;
    let daily_micros = Policy::read()
        .map_err(|_| QueueError::Conflict("请管理员核对账号额度配置".into()))?
        .daily;
    let since = chrono::Utc::now()
        .format("%Y-%m-%dT00:00:00.000Z")
        .to_string();
    let used_tokens = if daily_tokens > 0 {
        db::turns::tokens_since(&mut *db, user, &since).await?
    } else {
        0
    };
    let used_micros = if daily_micros > 0 {
        db::account_limits::spent(&mut *db, user).await?
    } else {
        0
    };
    Ok(ModelMenu {
        follow,
        options,
        selected,
        daily_tokens,
        used_tokens,
        daily_micros,
        used_micros,
        dynamic_items,
    })
}

pub async fn resolve(
    s: &AppState,
    db: &mut SqliteConnection,
    user: &str,
    bot: &str,
    input: &Input,
    content: &str,
) -> Result<ModelChoice, QueueError> {
    let choices = menu(s, db, user, bot, None).await?;
    let requested = input
        .model_choice
        .as_ref()
        .or(choices.follow.as_ref())
        .filter(|v| choices.check(v))
        .ok_or_else(|| QueueError::Conflict("重新选择可用模型后继续".into()))?;
    if choices.budget_blocked(content) {
        return Err(QueueError::CapacityBudget);
    }
    Ok(requested.clone())
}
