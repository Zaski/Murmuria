//! What the heads keep in order by themselves: the ideas the agents leave, which their head joins, drops or turns into
//! a feature, and the queue, which Product puts by what each feature is worth to the owner.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::{Sqlite, now_ms};
use crate::envelope::{Envelope, Sealed};

use crate::text_call::{self, Ask};
use crate::work::{NewTask, notice_part};

/// How many ideas a head goes through in one call.
const BATCH: i64 = 40;
/// How many batches at most are gone through after one feature.
const BATCHES: usize = 3;
/// Fewer ideas than this wait for company.
const ENOUGH: usize = 8;
const MAX_FEATURES: usize = 2;
const TEXT_CHARS: usize = 400;
/// How many finished features a head is shown, the newest first.
const BUILT: i64 = 60;
const DAY_MS: i64 = 86_400_000;
const VALUES: &[&str] = &["high", "medium", "low"];

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Idea {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub details: String,
    pub created_at: i64,
}

/// A feature an idea may already be covered by: finished since the idea was written, or on its way.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Covering {
    pub id: i64,
    pub title: String,
    pub done_when: String,
    /// When it was finished; none for one on its way.
    pub done_at: Option<i64>,
}

/// A piece that has not started, as the queue shows it.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Queued {
    pub id: i64,
    pub title: String,
    pub summary: String,
    pub objective: String,
    pub value: String,
    pub size: String,
    pub waits: String,
    pub ranked: bool,
}

/// Why the queue goes as it does, for the board.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct QueueOrder {
    pub why: String,
    pub created_at: i64,
}

pub trait UpkeepStore: Send + Sync {
    /// The ideas of the agents nobody has looked at, of the department with the oldest one.
    fn team_ideas(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<(String, Vec<Idea>), sqlx::Error>> + Send;
    /// What may cover an idea written since then: the features finished after it, and the ones on their way.
    fn covering(
        &self,
        project: i64,
        since: i64,
    ) -> impl Future<Output = Result<Vec<Covering>, sqlx::Error>> + Send;
    /// Leave an idea in this state, for the owner or the team, with why. `words` are the title and text the owner reads,
    /// for one that goes to them.
    fn settle_idea(
        &self,
        id: i64,
        state: &str,
        audience: &str,
        why: &str,
        words: (&str, &str),
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    fn queued(&self, project: i64)
    -> impl Future<Output = Result<Vec<Queued>, sqlx::Error>> + Send;
    /// Put the queue in this order: (piece, value), the first to go first.
    fn put_in_order(
        &self,
        project: i64,
        order: &[(i64, String)],
        why: &str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    fn queue_order(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<QueueOrder>, sqlx::Error>> + Send;
    /// The language of the owner's last request that says one.
    fn owner_speaks(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<String>, sqlx::Error>> + Send;
}

impl UpkeepStore for Sqlite {
    async fn team_ideas(&self, project: i64) -> Result<(String, Vec<Idea>), sqlx::Error> {
        let department: Option<String> = sqlx::query_scalar(
            "SELECT department FROM backlog WHERE project_id = ? AND audience = 'team' AND state = 'proposed'
             ORDER BY id LIMIT 1",
        )
        .bind(project)
        .fetch_optional(&self.pool)
        .await?;
        let Some(department) = department else {
            return Ok(Default::default());
        };
        let ideas = sqlx::query_as(
            "SELECT id, kind, title, details, created_at FROM backlog
             WHERE project_id = ? AND audience = 'team' AND state = 'proposed' AND department = ?
             ORDER BY id LIMIT ?",
        )
        .bind(project)
        .bind(&department)
        .bind(BATCH)
        .fetch_all(&self.pool)
        .await?;
        Ok((department, ideas))
    }

    async fn covering(&self, project: i64, since: i64) -> Result<Vec<Covering>, sqlx::Error> {
        sqlx::query_as(
            "SELECT id, title, done_when, iif(state = 'done', coalesce(integrated_at, updated_at), NULL) AS done_at
             FROM tasks
             WHERE project_id = ?1 AND parent_id IS NULL AND state <> 'cancelled'
               AND (state <> 'done' OR coalesce(integrated_at, updated_at) >= ?2)
             ORDER BY state = 'done', coalesce(integrated_at, updated_at) DESC, id DESC LIMIT ?3",
        )
        .bind(project)
        .bind(since)
        .bind(BUILT)
        .fetch_all(&self.pool)
        .await
    }

    async fn settle_idea(
        &self,
        id: i64,
        state: &str,
        audience: &str,
        why: &str,
        words: (&str, &str),
    ) -> Result<(), sqlx::Error> {
        let now = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        // What goes on to the owner is said in the owner's words.
        sqlx::query(
            "UPDATE backlog SET state = ?1, audience = ?2, updated_at = ?3,
               title = iif(?2 = 'owner' AND ?5 <> '', ?5, title),
               details = iif(?2 = 'owner' AND ?5 <> '', ?6, details)
             WHERE id = ?4",
        )
        .bind(state)
        .bind(audience)
        .bind(now)
        .bind(id)
        .bind(words.0)
        .bind(words.1)
        .execute(&mut *tx)
        .await?;
        if !why.trim().is_empty() {
            sqlx::query(
                "INSERT INTO backlog_comments(backlog_id, body, author, created_at) VALUES (?, ?, 'head', ?)",
            )
            .bind(id)
            .bind(why.trim())
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }

    async fn queued(&self, project: i64) -> Result<Vec<Queued>, sqlx::Error> {
        sqlx::query_as(
            "SELECT t.id, coalesce(nullif(trim(t.owner_title), ''), t.title) AS title, t.owner_summary AS summary,
                    coalesce(o.title, '') AS objective, t.value, t.size, t.rank IS NOT NULL AS ranked,
                    coalesce((SELECT group_concat(d.depends_on, ' ') FROM task_dependencies d
                              JOIN tasks x ON x.id = d.depends_on
                              WHERE d.task_id = t.id AND x.state NOT IN ('done', 'cancelled')), '') AS waits
             FROM tasks t LEFT JOIN objectives o ON o.id = t.objective_id
             WHERE t.project_id = ? AND t.parent_id IS NULL AND t.state = 'todo'
               AND NOT EXISTS (SELECT 1 FROM tasks c WHERE c.parent_id = t.id)
             ORDER BY t.rank IS NULL, t.rank, t.id",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await
    }

    async fn put_in_order(
        &self,
        project: i64,
        order: &[(i64, String)],
        why: &str,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for (n, (id, value)) in order.iter().enumerate() {
            sqlx::query("UPDATE tasks SET rank = ?, value = ? WHERE id = ? AND project_id = ? AND state = 'todo'")
                .bind(n as i64 + 1)
                .bind(value)
                .bind(id)
                .bind(project)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO queue_orders(project_id, why, created_at) VALUES (?, ?, ?)")
            .bind(project)
            .bind(why)
            .bind(now_ms())
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    async fn queue_order(&self, project: i64) -> Result<Option<QueueOrder>, sqlx::Error> {
        sqlx::query_as(
            "SELECT why, created_at FROM queue_orders WHERE project_id = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(project)
        .fetch_optional(&self.pool)
        .await
    }

    async fn owner_speaks(&self, project: i64) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT language FROM requests WHERE project_id = ? AND language <> '' ORDER BY id DESC LIMIT 1",
        )
        .bind(project)
        .fetch_optional(&self.pool)
        .await
    }
}

const IDEAS_HEAD: &str = "You are the head of a department in Murmuria, a studio of AI agents. While they work, your \
starlings write down what they see that could be better. You go through those notes so that the owner never has to.";

const QUEUE_HEAD: &str = "You are the head of Product in Murmuria, a studio of AI agents. You decide in which order the \
features are made, so that the owner gets first what is worth most to them.";

/// What a head decides of one idea.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Ruling {
    idea: i64,
    verdict: String,
    into: i64,
    why: String,
    owner_title: String,
    owner_text: String,
}

/// A feature a head makes out of several ideas.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Joined {
    title: String,
    owner_title: String,
    gives: String,
    objective: String,
    done_when: String,
    value: String,
    ideas: Vec<i64>,
}

/// How long ago, in days: a head compares dates better than instants.
fn days(now: i64, at: i64) -> i64 {
    (now - at).max(0) / DAY_MS
}

fn ideas_message(
    ideas: &[Idea],
    covering: &[Covering],
    department: &str,
    prototype: bool,
    language: &str,
    now: i64,
) -> Sealed {
    Envelope::new(IDEAS_HEAD)
        .say(
            "Each `idea` is one note of your department: its number, its kind, how many days ago it was written, its \
             title and its details. A note says how things were that day, not how they are now.",
        )
        .say(
            "Each `built` is a feature finished since the oldest of these notes, with how many days ago, and each \
             `coming` one that is under way or in the queue. Check every idea against them first: one that a feature \
             built later has solved is dropped, and one that a feature coming covers is dropped too, with that \
             feature's number in why. Never make a feature out of what is already built or coming.",
        )
        .say(
            "One ruling for each, in verdict. drop: it is not worth doing, it is out of date or it says nothing \
             concrete. join: another idea of the list says the same or covers it, and into is that one's number. keep: \
             it is worth doing some day, on its own. feature: it goes into one of your features. owner: only for what \
             changes what the owner sees or can do and only the owner can choose; it needs owner_title (at most eight \
             words) and owner_text (one or two sentences: what they would have and what it costs them), both in \
             `owner_language`, without jargon, names of files or code. Leave both empty in every other verdict. into \
             is 0 except for join. why: a few words.",
        )
        .say_if(
            prototype,
            "The project is a prototype: what only tidies the code, adds tests or covers rare cases is dropped or kept \
             for later, never a feature.",
        )
        .say(
            "features: at most two, and none is fine. Each joins several ideas that together fix something the owner \
             would notice, with the numbers of its ideas. title, objective and done_when in English for the team; \
             owner_title (at most six words) and gives (one sentence with what the owner will notice) in \
             `owner_language` and without jargon; value: what it is worth to the owner.",
        )
        .data("department", department)
        .data("owner_language", language)
        .items(
            "built",
            covering.iter().filter_map(|f| {
                let ago = days(now, f.done_at?);
                Some(format!("{} ({ago} days ago): {}\n{}", f.id, f.title, short(&f.done_when)))
            }),
        )
        .items(
            "coming",
            covering
                .iter()
                .filter(|f| f.done_at.is_none())
                .map(|f| format!("{}: {}\n{}", f.id, f.title, short(&f.done_when))),
        )
        .items(
            "idea",
            ideas.iter().map(|i| {
                let ago = days(now, i.created_at);
                format!("{} ({}, {ago} days ago): {}\n{}", i.id, i.kind, i.title, short(&i.details))
            }),
        )
        .seal()
}

fn short(text: &str) -> String {
    text.trim().chars().take(TEXT_CHARS).collect()
}

fn ideas_schema(ideas: &[Idea]) -> Value {
    let text = json!({"type": "string"});
    let ids: Vec<i64> = ideas.iter().map(|i| i.id).collect();
    json!({"type": "object", "additionalProperties": false, "required": ["rulings", "features"], "properties": {
        "rulings": {"type": "array", "minItems": ids.len(), "maxItems": ids.len(), "items": {
            "type": "object", "additionalProperties": false, "required": ["idea", "verdict", "into", "why", "owner_title", "owner_text"],
            "properties": {
                "idea": {"type": "integer", "enum": ids},
                "verdict": {"type": "string", "enum": ["drop", "join", "keep", "feature", "owner"]},
                "into": {"type": "integer"}, "why": text, "owner_title": text, "owner_text": text}}},
        "features": {"type": "array", "maxItems": MAX_FEATURES, "items": {
            "type": "object", "additionalProperties": false,
            "required": ["title", "owner_title", "gives", "objective", "done_when", "value", "ideas"],
            "properties": {
                "title": text, "owner_title": text, "gives": text, "objective": text, "done_when": text,
                "value": {"type": "string", "enum": VALUES},
                "ideas": {"type": "array", "items": {"type": "integer", "enum": ids}}}}}}})
}

/// Go through the agents' ideas, a department at a time. Gives how many were settled.
pub async fn ideas<S: crate::api::Store>(
    st: &crate::api::AppState<S>,
    project: i64,
    all: bool,
) -> usize {
    let mut settled = 0;
    let eff = text_call::effective(st, project).await;
    let prototype = crate::phase::Phase::of_project(&eff).is_prototype();
    let language =
        crate::orders::owner_language(st.store.owner_speaks(project).await.ok().flatten(), &eff);
    for _ in 0..BATCHES {
        let Ok((department, ideas)) = st.store.team_ideas(project).await else {
            break;
        };
        if ideas.is_empty() || (!all && ideas.len() < ENOUGH) {
            break;
        }
        let since = ideas.iter().map(|i| i.created_at).min().unwrap_or_default();
        // Without knowing what is built, an old note would be made again.
        let Ok(covering) = st.store.covering(project, since).await else {
            break;
        };
        let ask = Ask {
            role: "head",
            project,
            task: None,
            model: "head.model",
            effort: "writer.effort",
            schema: ideas_schema(&ideas),
            message: ideas_message(
                &ideas,
                &covering,
                &department,
                prototype,
                &language,
                now_ms(),
            ),
        };
        let Some(answer) = text_call::ask(st, ask).await else {
            break;
        };
        let rulings: Vec<Ruling> =
            serde_json::from_value(answer["rulings"].clone()).unwrap_or_default();
        let features: Vec<Joined> =
            serde_json::from_value(answer["features"].clone()).unwrap_or_default();
        let known = |id: i64| ideas.iter().any(|i| i.id == id);
        let mut made: Vec<(i64, i64)> = Vec::new();
        for f in features.into_iter().take(MAX_FEATURES) {
            let from: Vec<i64> = f.ideas.iter().copied().filter(|i| known(*i)).collect();
            if from.is_empty() || f.title.trim().is_empty() || f.objective.trim().is_empty() {
                continue;
            }
            let task = NewTask {
                title: f.title.clone(),
                objective: f.objective.clone(),
                done_when: f.done_when.clone(),
                size: "normal".into(),
                department: department.clone(),
                owner_summary: f.gives.clone(),
                value: f.value.clone(),
                ..NewTask::default()
            };
            let Ok(ids) = st.store.file_tasks(project, "", &[task], false).await else {
                continue;
            };
            if let Some(id) = ids.first() {
                let words = crate::cards::Words {
                    title: Some(f.owner_title.clone()),
                    ..Default::default()
                };
                let _ = st.store.set_words(*id, &words).await;
                made.extend(from.iter().map(|i| (*i, *id)));
            }
        }
        let before = settled;
        for r in rulings.iter().filter(|r| known(r.idea)) {
            let into = made.iter().find(|(i, _)| *i == r.idea).map(|(_, t)| *t);
            let (state, audience, why) = match (r.verdict.as_str(), into) {
                (_, Some(task)) => ("planned", "team", format!("T-{task}")),
                ("join", _) if known(r.into) && r.into != r.idea => {
                    ("dropped", "team", format!("→ {}. {}", r.into, r.why))
                }
                ("drop", _) => ("dropped", "team", r.why.clone()),
                // Without words the owner understands it stays with the team.
                ("owner", _) if !r.owner_title.trim().is_empty() => {
                    ("proposed", "owner", r.why.clone())
                }
                _ => ("open", "team", r.why.clone()),
            };
            if st
                .store
                .settle_idea(
                    r.idea,
                    state,
                    audience,
                    &notice_part(&why),
                    (r.owner_title.trim(), r.owner_text.trim()),
                )
                .await
                .is_ok()
            {
                settled += 1;
            }
        }
        st.emit("backlog", project, json!({}));
        if !made.is_empty() {
            st.emit("tasks", project, json!({}));
            st.pipeline.kick();
        }
        // An answer that settled nothing would be asked for again and again.
        if settled == before {
            break;
        }
    }
    settled
}

fn queue_message(queue: &[Queued], language: &str) -> Sealed {
    Envelope::new(QUEUE_HEAD)
        .say(
            "Each `feature` has not started: its number, its name, what the owner gets, what it is for, its size, the \
             value it has now and the ones it waits for.",
        )
        .say(
            "order: every feature once, the first to be made first, each with its value to the owner: high, medium or \
             low. What the owner will notice most goes first; at equal value, the small ones and the ones others wait \
             for; never one before those it waits for. Keep the present order where nothing asks for a change.",
        )
        .say(
            "why: one sentence in `owner_language`, without jargon, with what goes first and the reason, naming the \
             features as the owner knows them.",
        )
        .data("owner_language", language)
        .items(
            "feature",
            queue.iter().map(|q| {
                let or = |t: &str, none: &str| {
                    if t.trim().is_empty() { none.to_owned() } else { t.trim().to_owned() }
                };
                format!(
                    "{}: {}\nGives: {}\nFor: {}\nSize {}, value {}, waits for {}",
                    q.id,
                    q.title,
                    or(&q.summary, "not said"),
                    or(&q.objective, "not said"),
                    q.size,
                    or(&q.value, "not said"),
                    or(&q.waits, "none")
                )
            }),
        )
        .seal()
}

fn queue_schema(queue: &[Queued]) -> Value {
    let ids: Vec<i64> = queue.iter().map(|q| q.id).collect();
    json!({"type": "object", "additionalProperties": false, "required": ["order", "why"], "properties": {
        "why": {"type": "string"},
        "order": {"type": "array", "minItems": ids.len(), "maxItems": ids.len(), "items": {
            "type": "object", "additionalProperties": false, "required": ["feature", "value"],
            "properties": {
                "feature": {"type": "integer", "enum": ids},
                "value": {"type": "string", "enum": VALUES}}}}}})
}

/// The queue as it was answered: each feature once, and the ones it left out after the others, as they were.
fn read_order(queue: &[Queued], answer: &Value) -> Vec<(i64, String)> {
    let mut order: Vec<(i64, String)> = Vec::new();
    for o in answer["order"].as_array().into_iter().flatten() {
        let (Some(id), Some(value)) = (o["feature"].as_i64(), o["value"].as_str()) else {
            continue;
        };
        if queue.iter().any(|q| q.id == id)
            && VALUES.contains(&value)
            && !order.iter().any(|(i, _)| *i == id)
        {
            order.push((id, value.to_owned()));
        }
    }
    if order.is_empty() {
        return order;
    }
    for q in queue {
        if !order.iter().any(|(i, _)| *i == q.id) {
            order.push((q.id, q.value.clone()));
        }
    }
    order
}

/// Have Product put the queue in order when something new is in it, or when asked to.
pub async fn order_queue<S: crate::api::Store>(
    st: &crate::api::AppState<S>,
    project: i64,
    asked: bool,
) {
    if !crate::pipeline::department_on(st, project, "product").await {
        return;
    }
    let queue = st.store.queued(project).await.unwrap_or_default();
    if queue.len() < 2 || !(asked || queue.iter().any(|q| !q.ranked)) {
        return;
    }
    let eff = text_call::effective(st, project).await;
    let language =
        crate::orders::owner_language(st.store.owner_speaks(project).await.ok().flatten(), &eff);
    let ask = Ask {
        role: "head",
        project,
        task: None,
        model: "head.model",
        effort: "writer.effort",
        schema: queue_schema(&queue),
        message: queue_message(&queue, &language),
    };
    let Some(answer) = text_call::ask(st, ask).await else {
        return;
    };
    let order = read_order(&queue, &answer);
    let why: String = notice_part(answer["why"].as_str().unwrap_or_default())
        .chars()
        .take(TEXT_CHARS)
        .collect();
    if !order.is_empty() && st.store.put_in_order(project, &order, &why).await.is_ok() {
        st.emit("tasks", project, json!({}));
    }
}

/// One at a time in the whole core: what one leaves is what the next starts from.
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// After a feature, apart from the work: settle what was on trial, look again when it is due, go through the ideas and
/// put the queue in order.
pub fn after_feature<S: crate::api::Store>(st: &crate::api::AppState<S>, project: i64) {
    let st = st.clone();
    tokio::spawn(async move {
        let _turn = BUSY.lock().await;
        crate::improve::cycle(&st, project, false).await;
        ideas(&st, project, false).await;
        order_queue(&st, project, false).await;
    });
}

/// The same when the owner asks for it: a look now, with every idea still waiting.
pub fn now<S: crate::api::Store>(st: &crate::api::AppState<S>, project: i64) {
    let st = st.clone();
    tokio::spawn(async move {
        // A look already under way is the look that was asked for.
        let Ok(_turn) = BUSY.try_lock() else {
            return;
        };
        crate::improve::cycle(&st, project, true).await;
        while ideas(&st, project, true).await > 0 {}
        order_queue(&st, project, true).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{NewProject, ProjectStore};
    use crate::work::{NewBacklog, WorkStore};

    fn queued(id: i64, value: &str) -> Queued {
        Queued {
            id,
            title: format!("F{id}"),
            summary: String::new(),
            objective: String::new(),
            value: value.into(),
            size: "normal".into(),
            waits: String::new(),
            ranked: false,
        }
    }

    #[test]
    fn the_queue_keeps_every_feature_once_whatever_the_answer_says() {
        let queue = [queued(1, "low"), queued(2, ""), queued(3, "medium")];
        let answer = json!({"why": "x", "order": [
            {"feature": 3, "value": "high"}, {"feature": 9, "value": "high"}, {"feature": 3, "value": "low"},
            {"feature": 1, "value": "enormous"}, {"feature": 2, "value": "low"}]});
        let order = read_order(&queue, &answer);
        assert_eq!(
            order,
            [(3, "high".into()), (2, "low".into()), (1, "low".into())]
        );
        assert!(
            read_order(&queue, &json!({})).is_empty(),
            "nothing said, nothing moved"
        );
    }

    #[tokio::test]
    async fn what_agents_leave_goes_to_their_head_and_product_ideas_to_the_owner() {
        let (db, dir) = crate::db::tests::store("upkeep").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = db.create_project(new).await.unwrap().id;
        let add = async |kind: &str, author: &str, department: &str| {
            let e = NewBacklog {
                kind: kind.into(),
                title: format!("{kind} by {author}"),
                details: String::new(),
                trigger_note: String::new(),
                department: department.into(),
            };
            db.add_backlog(p, e, author, "proposed").await.unwrap()
        };
        let tidy = add("improvement", "starling", "uiux").await;
        let product = add("feature", "starling", "uiux").await;
        let mine = add("improvement", "user", "").await;
        assert_eq!(tidy.audience, "team");
        assert_eq!(
            (product.audience.as_str(), mine.audience.as_str()),
            ("team", "owner")
        );
        db.settle_idea(
            product.id,
            "proposed",
            "owner",
            "a choice",
            ("Modo tele", "Se ve en la tele."),
        )
        .await
        .unwrap();
        let passed = db.backlog_entry(product.id).await.unwrap().unwrap();
        assert_eq!(
            (
                passed.audience.as_str(),
                passed.title.as_str(),
                passed.details.as_str()
            ),
            ("owner", "Modo tele", "Se ve en la tele.")
        );
        let (department, ideas) = db.team_ideas(p).await.unwrap();
        assert_eq!(
            (department.as_str(), ideas.len(), ideas[0].id),
            ("uiux", 1, tidy.id)
        );
        let asked = ideas_message(&ideas, &[], &department, true, "es", now_ms())
            .text()
            .to_owned();
        assert!(asked.contains("improvement by starling") && asked.contains("prototype"));
        assert_eq!(
            ideas_schema(&ideas)["properties"]["rulings"]["maxItems"],
            json!(1)
        );
        db.settle_idea(tidy.id, "dropped", "team", "out of date", ("", ""))
            .await
            .unwrap();
        assert!(db.team_ideas(p).await.unwrap().1.is_empty());
        let said = db.backlog_comments(tidy.id).await.unwrap();
        assert_eq!((said.len(), said[0].author.as_str()), (1, "head"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_head_sees_what_was_built_since_a_note_and_what_is_on_its_way() {
        let (db, dir) = crate::db::tests::store("upkeep-covering").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = db.create_project(new).await.unwrap().id;
        let task = |t: &str| NewTask {
            title: t.into(),
            done_when: format!("{t} works."),
            ..NewTask::default()
        };
        let ids = db
            .file_tasks(
                p,
                "",
                &[task("Old"), task("Vetoes"), task("Map"), task("Gone")],
                false,
            )
            .await
            .unwrap();
        let now = now_ms();
        for (id, state, at) in [
            (ids[0], "done", now - 9 * DAY_MS),
            (ids[1], "done", now - DAY_MS),
            (ids[3], "cancelled", now),
        ] {
            sqlx::query("UPDATE tasks SET state = ?, integrated_at = ? WHERE id = ?")
                .bind(state)
                .bind(at)
                .bind(id)
                .execute(&db.pool)
                .await
                .unwrap();
        }
        let covering = db.covering(p, now - 3 * DAY_MS).await.unwrap();
        let seen: Vec<_> = covering.iter().map(|f| (f.id, f.done_at)).collect();
        assert_eq!(seen, [(ids[2], None), (ids[1], Some(now - DAY_MS))]);
        let idea = Idea {
            id: 7,
            kind: "improvement".into(),
            title: "Show the vetoes in the settings".into(),
            details: String::new(),
            created_at: now - 3 * DAY_MS,
        };
        let asked = ideas_message(&[idea], &covering, "uiux", false, "es", now)
            .text()
            .to_owned();
        assert!(asked.contains(&format!("{} (1 days ago): Vetoes\nVetoes works.", ids[1])));
        assert!(asked.contains(&format!("{}: Map\nMap works.", ids[2])));
        assert!(asked.contains("7 (improvement, 3 days ago): Show the vetoes in the settings"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn product_puts_the_queue_in_order_and_the_board_says_why() {
        let (db, dir) = crate::db::tests::store("upkeep-queue").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = db.create_project(new).await.unwrap().id;
        let task = |t: &str| NewTask {
            title: t.into(),
            ..NewTask::default()
        };
        let ids = db
            .file_tasks(p, "", &[task("A"), task("B")], false)
            .await
            .unwrap();
        let queue = db.queued(p).await.unwrap();
        assert!(queue.len() == 2 && queue.iter().all(|q| !q.ranked));
        let order = [(ids[1], "high".to_owned()), (ids[0], "low".to_owned())];
        db.put_in_order(p, &order, "B va antes.").await.unwrap();
        let queue = db.queued(p).await.unwrap();
        assert_eq!(
            queue.iter().map(|q| q.id).collect::<Vec<_>>(),
            [ids[1], ids[0]]
        );
        assert!(queue.iter().all(|q| q.ranked));
        let board = crate::cards::CardStore::owner_board(&db, p, false)
            .await
            .unwrap();
        assert_eq!(board.ordered.unwrap().why, "B va antes.");
        let _ = std::fs::remove_dir_all(dir);
    }
}
