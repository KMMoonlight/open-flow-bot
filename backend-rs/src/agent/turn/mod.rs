pub(crate) mod acceptance;
pub(crate) mod approval;
pub(crate) mod changes;
pub(crate) mod core;
pub(crate) mod discussion;
pub(crate) mod execute;
pub(crate) mod finish;
mod handoff;
pub(crate) mod hooks;
mod learning;
pub(crate) mod lifecycle;
pub(crate) mod persist;
pub(crate) mod plan;
mod planning;
pub(crate) mod recovery;
mod schedule;
mod smart;
pub(crate) mod step;
pub(crate) mod stream;

pub(crate) use approval::{ApprovalInputs, Resolved};
pub(crate) use execute::ExecEnd;
pub(crate) use finish::{StepEnd, StepOutcome};
pub(crate) use persist::{PersistInputs, StepFlow};
pub(crate) use plan::TurnPlan;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct TurnProgress {
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_timezone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    requested_job_call: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    direct_reads_after: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    declined: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    smart_allowed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unavailable: Vec<String>,
    in_batch: bool,
    memory_handled: bool,
    observed_tools: Vec<String>,
    steps_used: usize,
    edited_paths: Vec<String>,
    verify_rounds: usize,
    repair_rounds: usize,
    repair: Option<String>,
}

#[derive(serde::Deserialize)]
pub(crate) struct Checkpoint {
    next_step_v1: TurnProgress,
    pub(crate) after_seq: i64,
}

impl Checkpoint {
    pub(crate) fn resumable(turn: &crate::db::models::TurnRow) -> Option<Self> {
        use crate::db::status::TurnStatus;
        if turn.origin != "interactive"
            || !matches!(turn.status, TurnStatus::Interrupted | TurnStatus::Paused)
            || turn.cancel_requested != 0
        {
            return None;
        }
        serde_json::from_str(turn.pending_calls_json.as_deref()?).ok()
    }

    pub(crate) fn steps_used(&self) -> usize {
        self.next_step_v1.steps_used
    }
}

pub(crate) async fn ready_to_start<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    id: &str,
    timezone: Option<&str>,
) -> Result<(), sqlx::Error> {
    let progress = serde_json::to_string(&TurnProgress {
        chat_timezone: timezone.map(str::to_owned),
        ..TurnProgress::default()
    })
    .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    if !crate::db::turns::save_checkpoint(db, id, &progress).await? {
        return Err(sqlx::Error::RowNotFound);
    }
    Ok(())
}
