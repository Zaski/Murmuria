//! A call that works from its message alone: no tool, an empty folder and an answer made of fields.

use std::path::PathBuf;

use serde_json::Value;

use crate::claude::CallError;
use crate::envelope::Sealed;
use crate::pipeline::{self, Ending, Launch};
use crate::settings::Effective;

/// How the owner is spoken to in what Murmuria writes for them.
pub const TONE: &str = "Speak to the owner as a colleague would: in Spanish «tú», never «usted», and likewise in other \
languages.";

/// The call as a worker gets it.
#[derive(Debug, Clone)]
pub struct TextCall {
    pub role: &'static str,
    pub project: i64,
    pub task: Option<i64>,
    pub model: String,
    pub effort: String,
    pub cwd: PathBuf,
    pub schema: Value,
    pub message: Sealed,
}

/// What is asked, before it has a model.
pub struct Ask {
    pub role: &'static str,
    pub project: i64,
    pub task: Option<i64>,
    /// The settings that say its model and its effort.
    pub model: &'static str,
    pub effort: &'static str,
    pub schema: Value,
    pub message: Sealed,
}

/// The project's settings as its agents get them.
pub async fn effective<S: crate::api::Store>(
    st: &crate::api::AppState<S>,
    project: i64,
) -> Vec<Effective> {
    let global = st.store.settings(None).await.unwrap_or_default();
    let local = st.store.settings(Some(project)).await.unwrap_or_default();
    crate::settings::effective(&global, &local)
}

/// Ask and record the call. None when there is no usage or no model for it, or it failed: whoever asks goes on without.
pub async fn ask<S: crate::api::Store>(st: &crate::api::AppState<S>, a: Ask) -> Option<Value> {
    let eff = effective(st, a.project).await;
    let model = pipeline::setting(&eff, a.model)
        .as_str()
        .unwrap_or("sonnet")
        .to_owned();
    let call = crate::outage::gather::Call {
        project: a.project,
        role: a.role,
        model: &model,
        tools: false,
    };
    let crate::outage::gather::Plan::Run(seat) = crate::outage::gather::plan(st, call).await else {
        return None;
    };
    let effort = crate::settings::effort_flag(&pipeline::setting(&eff, a.effort));
    let launch = Launch::seated(a.project, a.task.unwrap_or(0), a.role, &seat, &effort);
    let cwd = st.pipeline.worktrees.join(a.role);
    let _ = std::fs::create_dir_all(&cwd);
    let out = st
        .pipeline
        .worker
        .text(TextCall {
            role: a.role,
            project: a.project,
            task: a.task,
            model: launch.model.clone(),
            effort: launch.effort.clone(),
            cwd,
            schema: a.schema,
            message: a.message,
        })
        .await;
    match out {
        Ok(reply) => {
            let ok = reply.structured.is_object();
            pipeline::record(st, &launch, &reply, ok, Ending::default()).await;
            ok.then_some(reply.structured)
        }
        // A model not ready yet made no call: nothing to record.
        Err(CallError::NotInstalled | CallError::Unavailable(_)) => None,
        Err(e) => {
            let end = Ending {
                note: pipeline::error_note(&e),
                ..Default::default()
            };
            let spent = crate::claude::take_spent(&st.pipeline.procs, launch.key);
            pipeline::record(st, &launch, &spent, false, end).await;
            None
        }
    }
}
