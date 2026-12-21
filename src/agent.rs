//! Long jobs share revision checks with interactive edits and report incremental progress.
use adovinci::{api, media::Cancel, store::Store};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    thread,
};
struct Job {
    cancel: Cancel,
    result: Arc<Mutex<Value>>,
    worker: Option<thread::JoinHandle<()>>,
}
#[derive(Default)]
pub struct Session {
    jobs: HashMap<String, Job>,
}
impl Session {
    pub fn call(&mut self, s: Store, req: Value) -> Result<Value> {
        let action = req["action"].as_str().context("action required")?;
        if matches!(action, "job" | "cancel" | "pause" | "resume") {
            let job = self
                .jobs
                .get(req["job"].as_str().context("job required")?)
                .context("unknown job")?;
            if action == "cancel" {
                job.cancel.cancel()
            }
            if matches!(action, "pause" | "resume") {
                job.cancel.pause(action == "pause")
            }
            let mut result = job.result.lock().unwrap().clone();
            if result["state"] == "running" {
                if let Some(encoder) = job.cancel.proxy_encoder() {
                    result["proxy_encoder"] = json!(encoder);
                }
                if job.cancel.paused() {
                    result["state"] = json!("paused")
                }
                if job.cancel.progress() > 0. {
                    result["progress"] = json!(job.cancel.progress())
                }
            }
            return Ok(result);
        }
        if req["background"] == true {
            ensure!(
                matches!(
                    action,
                    "review"
                        | "storyboard"
                        | "review_cuts"
                        | "audit"
                        | "frame"
                        | "audio_analysis"
                        | "render"
                        | "measure"
                        | "proxy"
                        | "transcribe"
                        | "analyze"
                        | "travel"
                        | "return"
                ),
                "unsupported background request"
            );
            ensure!(
                self.jobs
                    .values()
                    .filter(|j| j.worker.as_ref().is_some_and(|w| !w.is_finished()))
                    .count()
                    < 2,
                "two active jobs already"
            );
            let id = adovinci::model::uid();
            let cancel = Cancel::default();
            let stop = cancel.clone();
            let result = Arc::new(Mutex::new(json!({"state":"running","progress":0})));
            let state = result.clone();
            let started = std::time::Instant::now();
            let worker = thread::spawn(move || {
                let res = api::call(
                    &s,
                    &req,
                    &stop,
                    |v| *state.lock().unwrap() = json!({"state":"running","progress":v,"eta_seconds":started.elapsed().as_secs_f64()*(1.-v)/v.max(0.0001)}),
                );
                *state.lock().unwrap() = match res {
                    Ok(v) => json!({"state":"done","result":v}),
                    Err(e) => json!({"state":"error","error":format!("{e:#}")}),
                };
            });
            self.jobs.insert(
                id.clone(),
                Job {
                    cancel,
                    result,
                    worker: Some(worker),
                },
            );
            return Ok(json!({"job":id}));
        }
        api::call(&s, &req, &Cancel::default(), |v| {
            eprintln!("{}", json!({"progress":v}))
        })
    }
    pub fn finish(&mut self) -> bool {
        // EOF has no caller left to resume a job.
        for job in self.jobs.values() {
            job.cancel.pause(false)
        }
        let mut ok = true;
        for (id, j) in &mut self.jobs {
            if let Some(worker) = j.worker.take() {
                if worker.join().is_err() {
                    ok = false;
                    continue;
                }
                let result = j.result.lock().unwrap();
                if result["state"] == "error" {
                    ok = false
                }
                eprintln!("{}", json!({"job":id,"status":*result}))
            }
        }
        ok
    }
}
