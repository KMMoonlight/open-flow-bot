use super::{Policy, Request, ledger, tokens};
use crate::agent::{providers::Provider, types::ProviderEvent};
use axum::response::{
    IntoResponse, Response, Sse,
    sse::{Event, KeepAlive},
};
use futures_util::{FutureExt, stream};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::{convert::Infallible, panic::AssertUnwindSafe, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time};

pub(super) struct Job {
    pub db: SqlitePool,
    pub provider: Arc<dyn Provider>,
    pub model: String,
    pub is_mock: bool,
    pub policy: Policy,
    pub charge: String,
    pub estimate: i64,
}

struct Sink {
    request_id: String,
    seq: u64,
    sender: Option<mpsc::Sender<Event>>,
}

impl Sink {
    async fn emit(&mut self, mut data: Value) {
        let Some(sender) = &self.sender else { return };
        self.seq += 1;
        data["request_id"] = json!(self.request_id);
        data["seq"] = json!(self.seq);
        let event = Event::default().data(data.to_string());
        if sender
            .send_timeout(event, Duration::from_secs(3))
            .await
            .is_err()
        {
            self.sender = None;
        }
    }
}

#[derive(Default)]
struct Outcome {
    done: bool,
    invalid: bool,
    started: bool,
    reported: Option<(i64, i64)>,
    output_estimate: i64,
    output: Option<Sha256>,
}

impl Outcome {
    fn measure(&mut self, input: i64, output: i64) {
        if (0..=100_000_000).contains(&input)
            && (0..=100_000_000).contains(&output)
            && input + output > 0
        {
            self.reported = Some((input, output));
        }
    }

    async fn run(&mut self, job: &Job, req: Request, sink: &mut Sink) -> &'static str {
        match ledger::running(&job.db, &job.charge).await {
            Ok(true) => (),
            Ok(false) => return "cancelled",
            Err(_) => return "failed",
        }
        let allowed: Vec<_> = req
            .tools
            .iter()
            .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
            .collect();
        let (upstream, mut events) = mpsc::channel(32);
        let call = job.provider.stream_with_options(
            req.messages,
            req.tools,
            &job.model,
            req.options,
            upstream,
        );
        tokio::pin!(call);
        let timeout = time::sleep(Duration::from_secs(900));
        tokio::pin!(timeout);
        let mut check = time::interval_at(
            time::Instant::now() + Duration::from_millis(500),
            Duration::from_millis(500),
        );
        check.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let mut result = None;
        let mut pending = Vec::new();
        let mut closed = false;
        self.started = true;
        let status = loop {
            if closed && result.is_some() {
                break if result == Some(true)
                    && self.done
                    && !self.invalid
                    && crate::agent::sse::valid_calls(&pending)
                {
                    if !pending.is_empty() {
                        let data = json!({"type":"tool_calls","calls":pending});
                        self.output_estimate += tokens::estimate(&data.to_string());
                        sink.emit(data).await;
                    }
                    "completed"
                } else {
                    "failed"
                };
            }
            tokio::select! {
                _=&mut timeout=>break "interrupted",
                _=check.tick()=>match ledger::running(&job.db,&job.charge).await{
                    Ok(true)=>(),
                    Ok(false)=>break "cancelled",
                    Err(_)=>break "interrupted",
                },
                response=&mut call,if result.is_none()=>result=Some(response.is_ok()),
                event=events.recv(),if !closed=>{
                    match event{
                        None=>closed=true,
                        Some(ProviderEvent::Done)=>self.done=true,
                        Some(ProviderEvent::Usage{input_tokens,output_tokens})=>self.measure(input_tokens,output_tokens),
                        Some(ProviderEvent::Text(text))=>{
                            if let Some(hash)=&mut self.output{hash.update(text.as_bytes());}
                            self.output_estimate+=tokens::estimate(&text);
                            sink.emit(json!({"type":"text_delta","text":text})).await;
                        }
                        Some(ProviderEvent::Reasoning(value))=>{
                            self.output_estimate+=tokens::estimate(&value.to_string());
                            sink.emit(json!({"type":"reasoning","value":value})).await;
                        }
                        Some(ProviderEvent::ToolCalls(calls))=>{
                            if self.done || calls.iter().any(|c|!allowed.contains(&c.name)){
                                self.invalid=true;
                            }else{
                                pending.extend(calls);
                            }
                        }
                    }
                }
            }
        };
        while let Ok(event) = events.try_recv() {
            if let ProviderEvent::Usage {
                input_tokens,
                output_tokens,
            } = event
            {
                self.measure(input_tokens, output_tokens);
            }
        }
        status
    }
}

pub(super) fn start(req: Request, job: Job) -> Response {
    let (sender, rx) = mpsc::channel(64);
    let mut sink = Sink {
        request_id: req.request_id.clone(),
        seq: 0,
        sender: Some(sender),
    };
    tokio::spawn(async move {
        sink.emit(json!({"type":"accepted","model_id":req.model_id}))
            .await;
        let mut outcome = Outcome {
            output: req.assignment_id.as_ref().map(|_| Sha256::new()),
            ..Outcome::default()
        };
        let status = AssertUnwindSafe(outcome.run(&job, req, &mut sink))
            .catch_unwind()
            .await
            .unwrap_or("interrupted");
        let estimated = outcome.reported.is_none() && outcome.started;
        let (input, output) = outcome.reported.unwrap_or(if estimated {
            (job.estimate, outcome.output_estimate)
        } else {
            (0, 0)
        });
        let usage = ledger::Usage {
            input,
            output,
            estimated,
            confirmed: !estimated || job.is_mock,
            output_hash: outcome.output.map(|hash| format!("{:x}", hash.finalize())),
        };
        let result = ledger::finish(&job.db, &job.charge, status, usage, job.policy).await;
        sink.emit(json!({"type":"usage","input_tokens":input,"output_tokens":output,"estimated":estimated})).await;
        let terminal = match result.as_deref() {
            Ok("completed") => json!({"type":"done"}),
            Ok("cancelled") => json!({"type":"error","code":"cancelled","detail":"推理已取消"}),
            Ok("failed") => {
                json!({"type":"error","code":"provider_failed","detail":"模型未能完成本次回复"})
            }
            _ => json!({"type":"error","code":"interrupted","detail":"推理中断，请核对请求状态"}),
        };
        sink.emit(terminal).await;
    });
    let stream = stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|e| (Ok::<_, Infallible>(e), rx))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}
