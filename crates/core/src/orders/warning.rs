//! Cifra's warning that a head passed a starling more context than it needs: the rule, what an order's history keeps
//! of it, the line a head reads about it and the chat notice. No model is called anywhere here.

use serde::{Deserialize, Serialize};

use super::prompt::Context;
use crate::api::{AppState, Store};
use crate::pipeline::{Launch, notice_fingerprint};

/// The kind of the task event that keeps it, once per order.
pub const KIND: &str = "context_warning";

/// How many of the latest warnings a head reads.
pub const HEAD_LINES: i64 = 3;

/// What the passed part of a starling's message measured against the threshold, and what made it big.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    /// The passed part, in characters.
    pub chars: i64,
    /// The setting in force when it was seen.
    pub threshold: i64,
    /// The biggest block of the passed part: its label, what it comes from (an input's order) and its size.
    pub block: String,
    pub name: String,
    pub block_chars: i64,
}

impl Warning {
    /// The warning for a message that passed `context` against `threshold`: none when it is not over.
    pub fn of(context: &Context, threshold: i64) -> Option<Self> {
        if context.passed_chars <= threshold {
            return None;
        }
        let largest = context.largest.clone()?;
        Some(Self {
            chars: context.passed_chars,
            threshold,
            block: largest.label,
            name: largest.name,
            block_chars: largest.chars,
        })
    }

    /// Twice the threshold or more: big enough for Trina to tell the owner.
    pub fn oversized(&self) -> bool {
        self.chars >= self.threshold.saturating_mul(2)
    }

    /// What a head reads about the order `code` it wrote.
    pub fn line(&self, code: &str) -> String {
        let from = if self.name.is_empty() {
            self.block.clone()
        } else {
            format!("{} ({})", self.block, self.name)
        };
        format!(
            "{code}: {} characters passed, over {}; the biggest block was {from}, {} characters",
            self.chars, self.threshold, self.block_chars
        )
    }

    /// The text of the event, which the dossier and the head read back.
    pub fn note(&self) -> String {
        serde_json::json!(self).to_string()
    }

    pub fn from_note(note: &str) -> Option<Self> {
        serde_json::from_str(note).ok()
    }
}

/// What the head of `department` reads in its next prompt: its latest warnings, newest first. A read that fails
/// leaves it without them and goes to the log.
pub(crate) async fn head_lines<S: Store>(
    st: &AppState<S>,
    project: i64,
    department: &str,
) -> Vec<String> {
    match st
        .store
        .context_warnings(project, department, super::DEFAULT_DEPARTMENT, HEAD_LINES)
        .await
    {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|(code, note)| Warning::from_note(&note).map(|w| w.line(&code)))
            .collect(),
        Err(e) => {
            crate::steps::note(format!(
                "project {project}: the context warnings of {department} were not read: {e}"
            ));
            Vec::new()
        }
    }
}

/// The notice that tells the owner a piece has an oversized order: `context_big|<piece>`.
fn notice_body(piece: i64) -> String {
    format!("context_big|{piece}")
}

/// A starling call of a task has ended with `context` given: warn about it when the head passed more than the
/// project's threshold. The task keeps one event for the first time (whatever the round), and the owner hears once
/// per piece when it passed twice the threshold. Never fails the call: what cannot be written goes to the log.
pub(crate) async fn check<S: Store>(st: &AppState<S>, l: &Launch, context: &Context) {
    if l.task <= 0 || context.passed_chars <= 0 {
        return;
    }
    let Some(threshold) = threshold(st, l).await else {
        return;
    };
    let Some(warning) = Warning::of(context, threshold) else {
        return;
    };
    if let Err(e) = st
        .store
        .add_task_event_once(l.task, KIND, &warning.note())
        .await
    {
        crate::steps::note(format!(
            "task {}: the context warning was not kept: {e}",
            l.task
        ));
    }
    if warning.oversized() {
        tell_owner(st, l).await;
    }
}

/// The threshold the launch carries from its order's settings; read from the store only for a call that has none.
/// None when it cannot be read, which goes to the log.
async fn threshold<S: Store>(st: &AppState<S>, l: &Launch) -> Option<i64> {
    if l.warn_chars > 0 {
        return Some(l.warn_chars);
    }
    match (
        st.store.settings(None).await,
        st.store.settings(Some(l.project)).await,
    ) {
        (Ok(g), Ok(p)) => Some(crate::settings::context_warn_chars(
            &crate::settings::effective(&g, &p),
        )),
        (Err(e), _) | (_, Err(e)) => {
            crate::steps::note(format!(
                "task {}: the context threshold was not read: {e}",
                l.task
            ));
            None
        }
    }
}

/// The owner's chat notice for the piece of the order under way, once per piece.
async fn tell_owner<S: Store>(st: &AppState<S>, l: &Launch) {
    let piece = match st.store.work_order(l.task).await {
        Ok(order) => order.map_or(l.task, |o| o.piece_id),
        Err(e) => {
            crate::steps::note(format!(
                "task {}: its piece was not read for the context notice: {e}",
                l.task
            ));
            return;
        }
    };
    let body = notice_body(piece);
    let posted = st
        .store
        .add_task_notice_once(l.project, piece, &body, &notice_fingerprint(&body, ""))
        .await;
    if let Err(e) = &posted {
        crate::steps::note(format!(
            "task {piece}: the context notice was not posted: {e}"
        ));
    }
    crate::pipeline::announce(st, l.project, piece, &body, posted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orders::prompt::Largest;

    fn context(passed: i64) -> Context {
        Context {
            brief_chars: passed + 500,
            passed_chars: passed,
            largest: Some(Largest {
                label: "input".into(),
                name: "O-3 Notes".into(),
                chars: passed - 100,
            }),
        }
    }

    #[test]
    fn a_message_is_warned_about_only_past_the_threshold() {
        assert_eq!(Warning::of(&context(1000), 1000), None);
        let w = Warning::of(&context(1001), 1000).expect("over");
        assert_eq!((w.chars, w.threshold, w.block_chars), (1001, 1000, 901));
        assert_eq!(Warning::of(&Context::default(), 1000), None);
    }

    #[test]
    fn twice_the_threshold_is_oversized() {
        let at = |passed| Warning::of(&context(passed), 1000).expect("over");
        assert!(!at(1999).oversized());
        assert!(at(2000).oversized());
    }

    #[test]
    fn the_line_a_head_reads_names_the_order_and_the_biggest_block() {
        let w = Warning::of(&context(30_000), 12_000).expect("over");
        let line = w.line("W-4.2");
        assert!(line.starts_with("W-4.2: 30000 characters passed, over 12000"));
        assert!(line.contains("input (O-3 Notes), 29900 characters"));
        assert_eq!(Warning::from_note(&w.note()), Some(w));
    }
}
