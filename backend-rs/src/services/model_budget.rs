use crate::agent::{
    providers::{Provider, RequestOptions},
    types::{Message, ProviderEvent},
};
use crate::db::account_limits as store;
use serde_json::Value;
use sqlx::SqlitePool;
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Clone, Copy)]
pub(crate) struct Policy {
    pub daily: i64,
    pub input: i64,
    pub output: i64,
    pub(crate) max_output: u32,
}
impl Policy {
    pub fn read() -> anyhow::Result<Self> {
        fn number(key: &str, default: i64) -> anyhow::Result<i64> {
            let raw = std::env::var(key).unwrap_or_default();
            if raw.trim().is_empty() {
                return Ok(default);
            }
            let n = raw.trim().parse::<i64>()?;
            anyhow::ensure!((0..=1_000_000_000_000).contains(&n), "{key} out of range");
            Ok(n)
        }
        let daily = number("USER_MODEL_DAILY_MICRO_USD", 0)?;
        let input = number("MODEL_INPUT_MICRO_USD_PER_KTOK", 0)?;
        let output = number("MODEL_OUTPUT_MICRO_USD_PER_KTOK", 0)?;
        let cap = number("MODEL_BUDGET_MAX_OUTPUT", 4096)?;
        anyhow::ensure!(
            daily == 0 || (input > 0 && output > 0 && (1..=1_000_000).contains(&cap)),
            "configure positive MODEL_INPUT_MICRO_USD_PER_KTOK, MODEL_OUTPUT_MICRO_USD_PER_KTOK and MODEL_BUDGET_MAX_OUTPUT with a daily budget"
        );
        Ok(Self {
            daily,
            input,
            output,
            max_output: cap as u32,
        })
    }
    pub(crate) fn minimum(&self, text: &str) -> i64 {
        self.cost(text.len().max(1) as i64, i64::from(self.max_output))
    }
    pub(crate) fn cost(&self, input: i64, output: i64) -> i64 {
        let micros = (i128::from(input) * i128::from(self.input)
            + i128::from(output) * i128::from(self.output)
            + 999)
            / 1000;
        i64::try_from(micros).unwrap_or(i64::MAX).max(1)
    }
}
struct AccountProvider {
    task: Option<super::task_budget::Task>,
    db: SqlitePool,
    config: Arc<crate::config::Config>,
    user: String,
    inner: Arc<dyn Provider>,
}
pub(crate) fn for_user(
    db: &SqlitePool,
    config: &Arc<crate::config::Config>,
    user: &str,
    inner: Arc<dyn Provider>,
) -> Arc<dyn Provider> {
    Arc::new(AccountProvider {
        task: super::task_budget::current(),
        db: db.clone(),
        config: config.clone(),
        user: user.into(),
        inner,
    })
}
pub(crate) fn input_bound(messages: &[Message], tools: &[Value]) -> anyhow::Result<i64> {
    let mut n = 512 + serde_json::to_vec(tools)?.len();
    for m in messages {
        n += 128
            + m.role.len()
            + m.content.len()
            + m.tool_call_id.as_ref().map_or(0, String::len)
            + serde_json::to_vec(&m.tool_calls)?.len()
            + serde_json::to_vec(&m.reasoning)?.len();
        for image in &m.images {
            n += image.data_base64.len().max(32768);
        }
    }
    Ok(n.try_into()?)
}

#[async_trait::async_trait]
impl Provider for AccountProvider {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.stream_with_options(messages, tools, model, RequestOptions::default(), tx)
            .await
    }
    async fn stream_with_options(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        mut options: RequestOptions,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let policy = Policy::read()?;
        let task = self.task.as_ref();
        let timeout = task.map(|t| t.remaining()).transpose()?;
        let priced = task.filter(|t| t.priced());
        if policy.daily == 0 && priced.is_none() {
            anyhow::ensure!(
                store::active(&self.db, &self.user).await?,
                "账号任务已暂停。"
            );
            let call = self
                .inner
                .stream_with_options(messages, tools, model, options, tx);
            return match timeout {
                Some(time) => tokio::time::timeout(time, call)
                    .await
                    .map_err(|_| anyhow::anyhow!("任务已达到执行时限"))?,
                None => call.await,
            };
        }
        let output = options
            .max_output_tokens
            .unwrap_or(policy.max_output)
            .min(policy.max_output)
            .max(1);
        options.max_output_tokens = Some(output);
        let amount = policy.cost(input_bound(&messages, &tools)?, output.into());
        let id = uuid::Uuid::new_v4().simple().to_string();
        if let Some(task) = priced {
            anyhow::ensure!(
                store::active(&self.db, &self.user).await?,
                "账号任务已暂停。"
            );
            task.reserve(amount).await?;
        }
        if policy.daily > 0
            && !store::reserve(&self.db, &self.user, &id, amount, policy.daily).await?
        {
            if let Some(task) = priced {
                task.settle(amount, 0).await?;
            }
            super::alerts::Alert::Cost
                .set(&self.db, Some(&self.config), &self.user, "account", true)
                .await;
            let _ = super::audit::record(
                &self.db,
                None,
                "model.daily_limit",
                Some(&self.user),
                serde_json::json!({"required_micros":amount,"daily_micros":policy.daily}),
            )
            .await;
            anyhow::bail!("本次请求所需额度超过今日余额，可缩短上下文或在 UTC 零点后继续。");
        }
        if policy.daily > 0 {
            super::alerts::Alert::Cost
                .set(&self.db, Some(&self.config), &self.user, "account", false)
                .await;
        }
        let (sender, mut rx) = mpsc::channel(32);
        let call = self
            .inner
            .stream_with_options(messages, tools, model, options, sender);
        let collect = async {
            let mut cost = None;
            while let Some(event) = rx.recv().await {
                if let ProviderEvent::Usage {
                    input_tokens,
                    output_tokens,
                } = &event
                {
                    if *input_tokens >= 0
                        && *output_tokens >= 0
                        && (*input_tokens > 0 || *output_tokens > 0)
                    {
                        cost = Some(policy.cost(*input_tokens, *output_tokens));
                    }
                }
                if tx.send(event).await.is_err() {
                    return None;
                }
            }
            cost
        };
        let run = async { tokio::join!(call, collect) };
        let (result, cost) = match timeout {
            Some(time) => tokio::time::timeout(time, run)
                .await
                .map_err(|_| anyhow::anyhow!("任务已达到执行时限"))?,
            None => run.await,
        };
        if let Some(actual) = cost {
            if let Some(task) = priced {
                task.settle(amount, actual).await?;
            }
            if policy.daily > 0 && result.is_ok() {
                store::settle(&self.db, &self.user, &id, actual).await?;
            }
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budget_rounds_up_and_bounds_outputs() {
        let p = Policy {
            daily: 4000,
            input: 1500,
            output: 2500,
            max_output: 512,
        };
        assert_eq!(p.cost(1, 0), 2);
        assert_eq!(p.cost(1000, 1000), 4000);
        assert_eq!(p.cost(i64::MAX, i64::MAX), i64::MAX);
        assert!(input_bound(&[Message::user("费用")], &[]).unwrap() > 6);
    }
}
