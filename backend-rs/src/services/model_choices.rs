use crate::{
    agent::{model_catalog::Model, reasoning, turn::TurnPlan},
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

impl ModelChoice {
    pub fn canonicalized(mut self) -> Self {
        if let Some(effort) = &self.effort {
            self.effort = Some(reasoning::canonical(&self.model, effort).into());
        }
        self
    }
}

#[derive(Serialize, TS)]
pub struct ModelOption {
    pub provider: String,
    pub model: String,
    pub name: Option<String>,
    pub effort: Option<String>,
    pub efforts: Vec<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub supports_reasoning_effort: Option<bool>,
    pub supports_tools: Option<bool>,
}

impl ModelOption {
    fn choice(&self) -> ModelChoice {
        ModelChoice {
            provider: self.provider.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }
}

#[derive(Serialize, TS)]
pub struct ModelMenu {
    pub follow: Option<ModelChoice>,
    pub options: Vec<ModelOption>,
    pub allow_manual: bool,
    pub selected: Option<ModelChoice>,
    pub daily_tokens: i64,
    pub used_tokens: i64,
    pub daily_micros: i64,
    pub used_micros: i64,
    pub dynamic_items: Vec<String>,
}

impl ModelMenu {
    fn option(&self, chosen: &ModelChoice) -> Option<&ModelOption> {
        self.options.iter().find(|v| {
            v.provider == chosen.provider
                && v.model == chosen.model
                && chosen.effort.as_ref().is_none_or(|e| v.efforts.contains(e))
        })
    }

    pub fn check(&self, chosen: &ModelChoice) -> bool {
        self.option(chosen).is_some()
    }

    fn resolved(&self, chosen: &ModelChoice) -> Option<ModelChoice> {
        let option = self.option(chosen)?;
        Some(if chosen.effort.is_some() {
            chosen.clone()
        } else {
            option.choice()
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
    let row = if bot.is_empty() {
        None
    } else {
        db::bots::get_bot(&mut *db, bot).await?
    };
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
    let (provider, model) = TurnPlan::resolve_route(&s.config, &s.providers, &layers, None, None);
    let profiles = db::model_profiles::list(&mut *db).await?;
    let providers = &s.providers;
    let mut options = Vec::<ModelOption>::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |p: &str, m: &str, entry: Option<&Model>| {
        if (p == "mock" && provider != "mock")
            || !providers.is_available(p)
            || m.is_empty()
            || (m == "mock-1" && p != "mock")
            || !seen.insert((p.to_owned(), m.to_owned()))
        {
            return;
        }
        let profile = profiles.iter().find(|c| c.provider == p && c.model == m);
        let capabilities = entry
            .map(|item| item.capabilities.clone())
            .unwrap_or_else(|| providers.capabilities(p, m));
        let caps = super::model_profiles::effective(capabilities, profile);
        options.push(ModelOption {
            provider: p.into(),
            model: m.into(),
            name: entry.and_then(|item| item.name.clone()),
            effort: caps
                .preferred_effort
                .or_else(|| caps.reasoning.default.map(str::to_owned)),
            efforts: caps
                .reasoning
                .levels
                .iter()
                .map(|v| v.to_string())
                .collect(),
            context_window: caps.context_window.or_else(|| settings::known_window(m)),
            max_output_tokens: caps.max_output_tokens,
            supports_images: caps.supports_images,
            supports_reasoning: caps.supports_reasoning,
            supports_reasoning_effort: caps.supports_reasoning_effort,
            supports_tools: caps.supports_tools,
        });
    };
    if let Some(m) = model.as_deref() {
        let catalog = providers.catalog(&provider);
        let entry = catalog.models.iter().find(|entry| entry.id == m);
        if !catalog.current || entry.is_some() {
            add(&provider, m, entry);
        }
    }
    for name in providers.names() {
        let catalog = providers.catalog(&name);
        if !catalog.current {
            if let Some(m) = providers.default_model(&name) {
                add(&name, &m, catalog.models.iter().find(|entry| entry.id == m));
            }
            for p in profiles.iter().filter(|p| p.provider == name) {
                add(
                    &name,
                    &p.model,
                    catalog.models.iter().find(|entry| entry.id == p.model),
                );
            }
        }
        for entry in catalog.models.iter() {
            add(&name, &entry.id, Some(entry));
        }
    }
    let follow = options
        .iter()
        .find(|c| c.provider == provider && Some(&c.model) == model.as_ref())
        .map(ModelOption::choice);
    let mut dynamic_items = vec![];
    let selected = if let Some(id) = conversation {
        dynamic_items = db::queue::pending(db, id)
            .await?
            .into_iter()
            .filter(|r| r.model_choice.is_none())
            .map(|r| r.id)
            .collect();
        store::preference(db, id)
            .await?
            .map(ModelChoice::canonicalized)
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
    let account_provider = layers
        .user
        .raw("model_provider")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&s.config.model_provider);
    let allow_manual =
        providers.is_available(account_provider) && !providers.catalog(account_provider).current;
    Ok(ModelMenu {
        follow,
        options,
        allow_manual,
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
        .and_then(|v| choices.resolved(v))
        .ok_or_else(|| QueueError::Conflict("重新选择可用模型后继续".into()))?;
    if choices.budget_blocked(content) {
        return Err(QueueError::CapacityBudget);
    }
    Ok(requested)
}
