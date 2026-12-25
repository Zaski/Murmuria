//! What a department head reads to review the delivery of one of its own starlings: its assignment, its board, the
//! other orders of the piece, the order under review and what the starling delivered. The head answers with the
//! reviewers' verdict ([`crate::pipeline::review_schema`], read by [`crate::pipeline::parse_review`]).

use std::path::PathBuf;

use super::prompt::{assigned, keep_to, with_retry};
use super::store::{HeadBoard, WorkOrderView};
use crate::api::{AppState, Store};
use crate::detect;
use crate::envelope::{Envelope, Sealed};
use crate::formation::OrderCtx;
use crate::pipeline::setting;
use crate::work::Task;

pub const HEAD_REVIEW: &str = "You are the head of a department in Murmuria, a studio where a team of AI agents \
(starlings) builds what the user asks; `you_are` says which. One of your own starlings has delivered a work order and \
you review that delivery against everything you know: your assignment and the owner's words, your department board, \
the other orders of the piece, the owner's rules and your lessons. Check that the delivery:
- does what the order's `do` and `done_when` ask;
- fits the piece's plan and what the other orders need from it;
- works;
- has nothing that only looks done: no stubs, placeholders or TODOs in place of the behaviour.
You read the project's files but cannot change anything. Answer with:
- verdict: approve when the delivery is right; otherwise changes.
- findings: each one concrete and fixable (say where and what to change), marked blocking, major or minor. Minor \
findings alone do not stop an approval.
- basis of each finding: bar (`done_when` is not met), rule (an owner's rule is broken), defect (a bug, a regression, \
a secret, personal data) or new (something the order does not ask for, which is minor at most).
- proof of each blocking or major finding: location (where is `path:line`, evidence the text there), command (where \
is the command you ran, evidence the output that shows the problem) or quote (evidence a passage of at least a few \
words, where the file it is in, `change` or `delivery`). A serious finding without proof that holds counts as minor; \
minor findings use proof kind none.
- summary: your judgement in one or two sentences.
Write findings in English. Never put secrets, personal paths or private data in your answer.";

/// Everything a head reads to review one delivery of its department.
#[derive(Debug, Clone, Default)]
pub struct HeadReviewInput {
    /// The piece the order belongs to: its objective and done_when are the head's assignment.
    pub piece: Task,
    /// One line about its own department.
    pub you_are: String,
    pub owner_language: String,
    pub board: HeadBoard,
    pub rules: Vec<String>,
    pub lessons: Vec<String>,
    /// The order under review.
    pub order: WorkOrderView,
    /// The order's title and what it asks the starling to do: the head's own words, from the order's task.
    pub title: String,
    pub what: String,
    /// When the order is done: its bar (`WorkOrderView::bar`, the done_when as it was written), never a done_when
    /// changed since.
    pub done_when: String,
    /// One line each about the other orders of the piece: code, title, state.
    pub orders: Vec<String>,
    /// What is decided or fixed already and must not be raised again.
    pub settled: Vec<String>,
    /// What the starling said it did.
    pub summary: String,
    /// What the starling ran to check it.
    pub checks: String,
    /// The text of a report order; empty for a change order.
    pub delivery: String,
    /// The change of a change order; empty for a report.
    pub diff: String,
    pub round: i64,
    pub rounds: i64,
    pub retry: Option<detect::Retry>,
    pub cwd: PathBuf,
    pub model: String,
    pub effort: String,
}

impl HeadReviewInput {
    /// Whether the order delivers a report, which the head reads without running anything.
    pub fn report(&self) -> bool {
        self.order.delivers == "report"
    }
}

/// The labels a head's review message may carry.
pub const HEAD_REVIEW_BLOCKS: &[&str] = &[
    "you_are",
    "owner_language",
    "assignment",
    "owners_words",
    "board_delivery",
    "board_open",
    "owner_rule",
    "lesson",
    "work_order",
    "do",
    "done_when",
    "file",
    "other_order",
    "settled",
    "starling_summary",
    "checks",
    "delivery",
    "change",
    "round",
    "retry_reason",
];

pub fn head_review_message(i: &HeadReviewInput) -> Sealed {
    let o = &i.order;
    let report = i.report();
    let e = Envelope::new(HEAD_REVIEW)
        .say(if report {
            "You cannot run commands: judge the report by what it says and by the project's files."
        } else {
            "You may run the project's checks to see that the change works; never change a file."
        })
        .say("`you_are` names your department, its head and its specialties.")
        .say("`owner_language` is the user's language.")
        .say(
            "`assignment` is your department's part of the request: its title, its objective with what the \
             project's direction told you, and when it is done.",
        )
        .say("`owners_words`, when present, holds the user's own words for the request, for the nuance.")
        .say(
            "Your department board: each `board_delivery` is what a piece yours waits for delivered, and each \
             `board_open` is another open piece of your department.",
        )
        .say(
            "`work_order` says which order is under review and who gave it, `do` what it asked and `done_when` \
             when it is done; each `file` is a project path it is about.",
        )
        .say("Each `other_order` is another order of the same piece: its code, title and state.")
        .say_if(
            !i.settled.is_empty(),
            "Each `settled` is decided or fixed already: never raise it again; a finding that repeats one is \
             dropped.",
        )
        .say("`starling_summary` is what the starling says it did, and `checks` what it ran to verify it.")
        .say(if report {
            "This order delivers a report: `delivery` is the starling's whole report."
        } else if i.diff.trim().is_empty() {
            "This order delivers a change, but there is no Git diff: read the files the starling names."
        } else {
            "This order delivers a change: `change` is the change the starling made to the project."
        })
        .say("`round` is this review's round out of the order's rounds.")
        .data("you_are", i.you_are.as_str())
        .data("owner_language", i.owner_language.as_str());
    let e = assigned(e, &i.piece, &i.board);
    let e = keep_to(e, &i.rules, &i.lessons);
    let head = if o.head.trim().is_empty() {
        "the head"
    } else {
        o.head.trim()
    };
    let e = e
        .data(
            "work_order",
            format!(
                "{} from {head} to a starling ({}): {}",
                o.code,
                o.specialty,
                i.title.trim()
            ),
        )
        .data("do", i.what.as_str())
        .data("done_when", i.done_when.as_str())
        .items("file", o.files.iter().map(String::as_str))
        .items("other_order", i.orders.iter().map(String::as_str))
        .items("settled", i.settled.iter().map(String::as_str))
        .data("starling_summary", i.summary.as_str())
        .data("checks", i.checks.as_str());
    let e = if report {
        e.data("delivery", i.delivery.as_str())
    } else {
        e.data_opt("change", i.diff.as_str())
    }
    .data("round", format!("{} of {}", i.round, i.rounds));
    with_retry(e, &i.retry).seal()
}

/// What the head of an order's department reads to review it, but for the delivery, the round and the retry: its
/// department and board, the user's language, its department's lessons, the owner's rules, the piece's other orders
/// and the order itself (its title and `do` from the order's task, its bar as `done_when`), on `head.model` and
/// `head.effort`.
pub(crate) async fn head_review_input<S: Store>(
    st: &AppState<S>,
    cx: &OrderCtx,
) -> HeadReviewInput {
    let (p, task) = (&cx.p, &cx.task);
    let key = if task.department.trim().is_empty() {
        super::DEFAULT_DEPARTMENT
    } else {
        task.department.as_str()
    };
    let all = st.store.departments(p.id, None).await.unwrap_or_default();
    let dept = super::department_of(&all, key);
    let key = dept.map_or(key, |d| d.key.as_str());
    let board = st
        .store
        .head_board(cx.piece.id, key)
        .await
        .unwrap_or_default();
    let language = st.store.piece_language(cx.piece.id).await.ok().flatten();
    let codes = st.store.orders_of_project(p.id).await.unwrap_or_default();
    let orders = st
        .store
        .tasks(p.id)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.parent_id == Some(cx.piece.id) && t.id != task.id)
        .map(|t| {
            let code = codes
                .get(&t.id)
                .map_or_else(|| format!("#{}", t.id), |o| o.code.clone());
            format!("{code} {} ({})", t.title.trim(), t.state)
        })
        .collect();
    HeadReviewInput {
        piece: cx.piece.clone(),
        you_are: dept
            .map(crate::departments::prompt_line)
            .unwrap_or_default(),
        owner_language: super::owner_language(language, &cx.eff),
        board,
        rules: cx.rules.clone(),
        lessons: crate::pipeline::active_lessons(st, p.id, key).await,
        order: cx.order.clone(),
        title: task.title.clone(),
        what: task.objective.clone(),
        done_when: cx.bar().to_owned(),
        orders,
        rounds: cx.limit,
        cwd: cx.cwd.clone(),
        model: setting(&cx.eff, "head.model")
            .as_str()
            .unwrap_or("opus")
            .to_owned(),
        effort: crate::settings::effort_flag(&setting(&cx.eff, "head.effort")),
        ..Default::default()
    }
}
