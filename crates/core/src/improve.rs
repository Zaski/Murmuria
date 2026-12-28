//! How the team improves the way it works. Every few finished features Murmuria measures them, which costs nothing; a
//! starling of Continuous improvement proposes a few changes from the numbers, its head approves them, and each one
//! goes with the measure it must better. A change that does not is undone. Security, spending and what the owner chose
//! are out of its reach: a change is a working rule for a department or one of a few settings.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::{Sqlite, now_ms};
use crate::envelope::{Envelope, Sealed};

use crate::text_call::{self, Ask};

/// How many finished features a cycle looks at, and a change has to prove itself in.
pub const FEATURES: usize = 3;
const MAX_CHANGES: usize = 3;
/// How many rules may be on trial or kept per department before a new one has to wait.
const MAX_RULES: usize = 8;
const TITLE_CHARS: usize = 90;
const TEXT_CHARS: usize = 320;

/// What a cycle measures, lower always better: estimated dollars, orders, deliveries per order, orders sent back in a
/// hundred, hours of agent work and failed calls, all per feature.
pub const MEASURES: &[&str] = &["cost", "orders", "passes", "returned", "hours", "faults"];

/// The departments whose way of working a cycle never changes: they are the ones that check the others.
const OFF_LIMITS: &[&str] = &["security", "quality"];

/// The settings a cycle may change, and only while the owner has not set them.
const LEVERS: &[&str] = &[
    "starling.effort",
    "head.effort",
    "coach.effort",
    "writer.effort",
];

/// One finished feature in numbers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct Feature {
    pub id: i64,
    pub title: String,
    pub finished: i64,
    pub cost: f64,
    pub orders: i64,
    pub passes: i64,
    pub returned: i64,
    pub hours: f64,
    pub faults: i64,
}

/// What a feature takes on average.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Measures {
    pub features: i64,
    pub cost: f64,
    pub orders: f64,
    pub passes: f64,
    pub returned: f64,
    pub hours: f64,
    pub faults: f64,
}

impl Measures {
    pub fn of(list: &[Feature]) -> Self {
        let n = list.len().max(1) as f64;
        let sum = |f: fn(&Feature) -> f64| list.iter().map(f).sum::<f64>();
        let orders = sum(|f| f.orders as f64);
        let each = |total: f64| if orders > 0.0 { total / orders } else { 0.0 };
        Self {
            features: list.len() as i64,
            cost: sum(|f| f.cost) / n,
            orders: orders / n,
            passes: each(sum(|f| f.passes as f64)),
            returned: 100.0 * each(sum(|f| f.returned as f64)),
            hours: sum(|f| f.hours) / n,
            faults: sum(|f| f.faults as f64) / n,
        }
    }

    pub fn get(&self, measure: &str) -> f64 {
        match measure {
            "cost" => self.cost,
            "orders" => self.orders,
            "passes" => self.passes,
            "returned" => self.returned,
            "hours" => self.hours,
            _ => self.faults,
        }
    }
}

/// A change of the way the team works, on trial or settled.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Change {
    pub id: i64,
    pub cycle_id: i64,
    pub title: String,
    pub why: String,
    pub kind: String,
    pub department: String,
    pub setting: String,
    pub value: String,
    pub previous: Option<String>,
    pub measure: String,
    pub baseline: f64,
    pub result: Option<f64>,
    pub state: String,
    pub created_at: i64,
    pub judged_at: Option<i64>,
}

/// A change as it was approved, before it is kept.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Proposal {
    pub title: String,
    pub why: String,
    pub kind: String,
    pub department: String,
    pub setting: String,
    pub value: String,
    pub measure: String,
}

/// What the owner reads of it in Team.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// The last features, and the ones before them.
    pub now: Measures,
    pub before: Measures,
    pub found: String,
    pub last: Option<i64>,
    /// Finished features until the next look.
    pub next_in: i64,
    pub changes: Vec<Tried>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tried {
    #[serde(flatten)]
    pub change: Change,
    /// How many finished features it has been on trial for.
    pub seen: i64,
}

/// Why a cycle starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Features,
    Overspent,
    RepeatedFault,
    Stalled,
    Asked,
}

impl Cause {
    fn as_str(self) -> &'static str {
        match self {
            Cause::Features => "features",
            Cause::Overspent => "overspent",
            Cause::RepeatedFault => "repeated_fault",
            Cause::Stalled => "stalled",
            Cause::Asked => "asked",
        }
    }
}

/// What went wrong since the last cycle, counted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trouble {
    /// Features stopped for what they had cost.
    pub overspent: i64,
    /// Failed calls by what they came to (`detect::Outcome`).
    pub outcomes: Vec<(String, i64)>,
}

/// The same kind of failure this many times is a fault that repeats.
const REPEATED: i64 = 3;

/// Whether a cycle is due, and why: every [`FEATURES`] finished features, or at the first one after something went
/// wrong.
pub fn due(finished: usize, t: &Trouble) -> Option<Cause> {
    if finished == 0 {
        return None;
    }
    if finished >= FEATURES {
        return Some(Cause::Features);
    }
    if t.overspent > 0 {
        return Some(Cause::Overspent);
    }
    let of = |k: &str| t.outcomes.iter().any(|(o, n)| o == k && *n > 0);
    if of(crate::detect::Outcome::Stalled.as_str()) {
        return Some(Cause::Stalled);
    }
    t.outcomes
        .iter()
        .any(|(_, n)| *n >= REPEATED)
        .then_some(Cause::RepeatedFault)
}

pub trait ImproveStore: Send + Sync {
    /// The last finished features of a project since a moment, newest first.
    fn finished_features(
        &self,
        project: i64,
        since: i64,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<Feature>, sqlx::Error>> + Send;
    fn trouble(
        &self,
        project: i64,
        since: i64,
    ) -> impl Future<Output = Result<Trouble, sqlx::Error>> + Send;
    /// When the last cycle was and what it found.
    fn last_cycle(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<(i64, String)>, sqlx::Error>> + Send;
    /// Every change, newest first.
    fn changes(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Change>, sqlx::Error>> + Send;
    fn change(
        &self,
        id: i64,
    ) -> impl Future<Output = Result<Option<(i64, Change)>, sqlx::Error>> + Send;
    /// Keep a cycle with its approved changes, each with what its measure is now, and put them to work.
    fn open_cycle(
        &self,
        project: i64,
        cause: Cause,
        now: &Measures,
        found: &str,
        changes: &[Proposal],
    ) -> impl Future<Output = Result<i64, sqlx::Error>> + Send;
    /// Settle a change: kept, or undone, which gives a setting back the value it had unless someone changed it since.
    fn settle_change(
        &self,
        project: i64,
        c: &Change,
        result: Option<f64>,
        kept: bool,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The working rules a department follows now.
    fn working_rules(
        &self,
        project: i64,
        department: &str,
    ) -> impl Future<Output = Result<Vec<String>, sqlx::Error>> + Send;
}

impl ImproveStore for Sqlite {
    async fn finished_features(
        &self,
        project: i64,
        since: i64,
        limit: i64,
    ) -> Result<Vec<Feature>, sqlx::Error> {
        sqlx::query_as(
            "WITH f AS (
               SELECT id, coalesce(nullif(trim(owner_title), ''), title) AS title, state_changed_at AS finished
               FROM tasks WHERE project_id = ?1 AND parent_id IS NULL AND state = 'done' AND state_changed_at > ?2
                 -- One closed by hand cost the team nothing, so it says nothing about how the team works.
                 AND EXISTS (SELECT 1 FROM runs r WHERE r.task_id = tasks.id
                             OR r.task_id IN (SELECT id FROM tasks o WHERE o.parent_id = tasks.id))
               ORDER BY state_changed_at DESC, id DESC LIMIT ?3),
             o AS (
               SELECT t.id, t.parent_id AS f,
                 (SELECT count(*) FROM runs r WHERE r.task_id = t.id AND r.role = 'starling' AND r.outcome = 'ok') AS n
               FROM tasks t JOIN f ON f.id = t.parent_id WHERE t.state = 'done')
             SELECT f.id, f.title, f.finished,
               (SELECT TOTAL(r.cost_usd) FROM runs r
                WHERE r.task_id = f.id OR r.task_id IN (SELECT id FROM tasks WHERE parent_id = f.id)) AS cost,
               (SELECT count(*) FROM o WHERE o.f = f.id) AS orders,
               (SELECT coalesce(sum(o.n), 0) FROM o WHERE o.f = f.id) AS passes,
               (SELECT count(*) FROM o WHERE o.f = f.id AND o.n > 1) AS returned,
               (SELECT TOTAL(r.duration_ms) / 3600000.0 FROM runs r
                WHERE r.task_id = f.id OR r.task_id IN (SELECT id FROM tasks WHERE parent_id = f.id)) AS hours,
               (SELECT count(*) FROM runs r WHERE r.outcome NOT IN ('', 'ok')
                AND (r.task_id = f.id OR r.task_id IN (SELECT id FROM tasks WHERE parent_id = f.id))) AS faults
             FROM f ORDER BY f.finished DESC, f.id DESC",
        )
        .bind(project)
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
    }

    async fn trouble(&self, project: i64, since: i64) -> Result<Trouble, sqlx::Error> {
        let overspent = sqlx::query_scalar(
            "SELECT count(*) FROM task_events e JOIN tasks t ON t.id = e.task_id
             WHERE t.project_id = ? AND e.kind = ? AND e.created_at > ?",
        )
        .bind(project)
        .bind(crate::orders::OVERSPENT)
        .bind(since)
        .fetch_one(&self.pool)
        .await?;
        let outcomes = sqlx::query_as(
            "SELECT outcome, count(*) FROM runs
             WHERE project_id = ? AND started_at > ? AND outcome NOT IN ('', 'ok') GROUP BY outcome ORDER BY 2 DESC",
        )
        .bind(project)
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        Ok(Trouble {
            overspent,
            outcomes,
        })
    }

    async fn last_cycle(&self, project: i64) -> Result<Option<(i64, String)>, sqlx::Error> {
        sqlx::query_as(
            "SELECT created_at, found FROM improvement_cycles WHERE project_id = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(project)
        .fetch_optional(&self.pool)
        .await
    }

    async fn changes(&self, project: i64) -> Result<Vec<Change>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM improvements WHERE project_id = ? ORDER BY id DESC")
            .bind(project)
            .fetch_all(&self.pool)
            .await
    }

    async fn change(&self, id: i64) -> Result<Option<(i64, Change)>, sqlx::Error> {
        let found: Option<Change> = sqlx::query_as("SELECT * FROM improvements WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        let Some(c) = found else { return Ok(None) };
        let project = sqlx::query_scalar("SELECT project_id FROM improvements WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        Ok(Some((project, c)))
    }

    async fn open_cycle(
        &self,
        project: i64,
        cause: Cause,
        now: &Measures,
        found: &str,
        changes: &[Proposal],
    ) -> Result<i64, sqlx::Error> {
        let at = now_ms();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let cycle: i64 = sqlx::query_scalar(
            "INSERT INTO improvement_cycles(project_id, cause, measures, found, created_at)
             VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(project)
        .bind(cause.as_str())
        .bind(json!(now).to_string())
        .bind(found)
        .bind(at)
        .fetch_one(&mut *tx)
        .await?;
        for c in changes {
            let previous: Option<String> =
                sqlx::query_scalar("SELECT value FROM settings WHERE project_id = ? AND key = ?")
                    .bind(project)
                    .bind(&c.setting)
                    .fetch_optional(&mut *tx)
                    .await?;
            sqlx::query(
                "INSERT INTO improvements(project_id, cycle_id, title, why, kind, department, setting, value, previous,
                                          measure, baseline, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(project)
            .bind(cycle)
            .bind(&c.title)
            .bind(&c.why)
            .bind(&c.kind)
            .bind(&c.department)
            .bind(&c.setting)
            .bind(&c.value)
            .bind(previous)
            .bind(&c.measure)
            .bind(now.get(&c.measure))
            .bind(at)
            .execute(&mut *tx)
            .await?;
            if c.kind == "setting" {
                put_setting(
                    &mut tx,
                    project,
                    &c.setting,
                    Some(&json!(c.value).to_string()),
                )
                .await?;
            }
        }
        tx.commit().await?;
        Ok(cycle)
    }

    async fn settle_change(
        &self,
        project: i64,
        c: &Change,
        result: Option<f64>,
        kept: bool,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE improvements SET state = ?, result = coalesce(?, result), judged_at = ? WHERE id = ?",
        )
        .bind(if kept { "kept" } else { "undone" })
        .bind(result)
        .bind(now_ms())
        .bind(c.id)
        .execute(&mut *tx)
        .await?;
        if !kept && c.kind == "setting" {
            let current: Option<String> =
                sqlx::query_scalar("SELECT value FROM settings WHERE project_id = ? AND key = ?")
                    .bind(project)
                    .bind(&c.setting)
                    .fetch_optional(&mut *tx)
                    .await?;
            if current.as_deref() == Some(json!(c.value).to_string().as_str()) {
                put_setting(&mut tx, project, &c.setting, c.previous.as_deref()).await?;
            }
        }
        tx.commit().await
    }

    async fn working_rules(
        &self,
        project: i64,
        department: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT value FROM improvements WHERE project_id = ? AND kind = 'rule' AND state IN ('trying', 'kept')
               AND department IN ('', ?) ORDER BY id",
        )
        .bind(project)
        .bind(department)
        .fetch_all(&self.pool)
        .await
    }
}

async fn put_setting(
    tx: &mut sqlx::SqliteConnection,
    project: i64,
    key: &str,
    value: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM settings WHERE project_id = ? AND key = ?")
        .bind(project)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    if let Some(v) = value {
        sqlx::query("INSERT INTO settings(project_id, key, value, updated_at) VALUES (?, ?, ?, ?)")
            .bind(project)
            .bind(key)
            .bind(v)
            .bind(now_ms())
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

const IMPROVER: &str = "You are a starling of the Continuous improvement department in Murmuria, a studio of AI \
agents. You look at how the last features went, in numbers, and propose how the team should work from now on so that \
the next ones go better. You change nothing yourself, read nothing else and run nothing.";

const IMPROVEMENT_HEAD: &str = "You are Silbo, head of Continuous improvement in Murmuria, a studio of AI agents. A \
starling of yours looked at how the last features went and proposes changes to the way the team works. You decide \
which ones are tried.";

/// What both of them are told of the numbers.
const NUMBERS_SAY: &str = "`last` and `before` are averages per feature, lower always better: cost in estimated \
dollars, orders, deliveries per order (passes), orders sent back in a hundred (returned), hours of agent work and \
failed calls (faults). Each `feature` is one of the last ones with its own numbers. `trouble` counts what went wrong.";

/// What may never be proposed, said to both.
const LIMITS_SAY: &str = "Never touch security, spending limits, permissions, the owner's rules, or the quality review: \
no change may skip or shorten a check to save time.";

struct Look<'a> {
    now: &'a Measures,
    before: &'a Measures,
    features: &'a [Feature],
    trouble: &'a Trouble,
}

impl Look<'_> {
    fn put(&self, e: Envelope) -> Envelope {
        let numbers = |m: &Measures| {
            if m.features == 0 {
                return "none".to_owned();
            }
            MEASURES
                .iter()
                .map(|k| format!("{k} {:.2}", m.get(k)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut trouble: Vec<String> = self
            .trouble
            .outcomes
            .iter()
            .map(|(k, n)| format!("{n} calls ended as {k}"))
            .collect();
        if self.trouble.overspent > 0 {
            trouble.push(format!(
                "{} features stopped past twice their forecast",
                self.trouble.overspent
            ));
        }
        e.data("last", numbers(self.now))
            .data("before", numbers(self.before))
            .items(
                "feature",
                self.features.iter().map(|f| {
                    format!(
                        "{}: cost {:.2}, orders {}, deliveries {}, sent back {}, hours {:.1}, faults {}",
                        f.title, f.cost, f.orders, f.passes, f.returned, f.hours, f.faults
                    )
                }),
            )
            .items("trouble", trouble)
    }
}

fn propose_message(
    look: &Look<'_>,
    tried: &[Change],
    levers: &[(String, String)],
    language: &str,
) -> Sealed {
    let e = Envelope::new(IMPROVER)
        .say(NUMBERS_SAY)
        .say(LIMITS_SAY)
        .say(
            "Propose at most three changes, the ones the numbers ask for: none is a good answer when nothing stands \
             out. A change is a rule, one sentence in English the heads and starlings of `department` will read before \
             each piece (what to do, never why), or one `lever`, a setting with the value it would get. Each goes with \
             the one measure it must better: it is undone if three more features do not show it.",
        )
        .say(
            "Each `tried` is a change already made, with how it went. Do not repeat one that was undone, nor one that \
             is still on trial.",
        )
        .say(
            "found: one sentence in `owner_language`, without jargon, with what stands out. title: the change in at most \
             ten words, and why: one sentence, both in `owner_language` and without jargon. value: the rule's sentence, \
             or the setting's value.",
        );
    look.put(e)
        .say(text_call::TONE)
        .data("owner_language", language)
        .items("lever", levers.iter().map(|(k, v)| format!("{k}: now {v}")))
        .items(
            "tried",
            tried.iter().take(12).map(|c| {
                let went = c.result.map_or(String::new(), |r| format!(", then {r:.2}"));
                format!(
                    "{} ({}; {} was {:.2}{went}): {}",
                    c.state, c.kind, c.measure, c.baseline, c.value
                )
            }),
        )
        .seal()
}

fn propose_schema(departments: &[String], levers: &[(String, String)]) -> Value {
    let text = json!({"type": "string"});
    let mut kinds = vec!["rule"];
    let mut settings = vec![String::new()];
    if !levers.is_empty() {
        kinds.push("setting");
        settings.extend(levers.iter().map(|(k, _)| k.clone()));
    }
    json!({"type": "object", "additionalProperties": false, "required": ["found", "changes"], "properties": {
        "found": text,
        "changes": {"type": "array", "maxItems": MAX_CHANGES, "items": {
            "type": "object", "additionalProperties": false,
            "required": ["title", "why", "kind", "department", "setting", "value", "measure"],
            "properties": {
                "title": text, "why": text,
                "kind": {"type": "string", "enum": kinds},
                "department": {"type": "string", "enum": departments},
                "setting": {"type": "string", "enum": settings},
                "value": text,
                "measure": {"type": "string", "enum": MEASURES}}}}}})
}

fn decide_message(look: &Look<'_>, proposals: &[Proposal]) -> Sealed {
    let e = Envelope::new(IMPROVEMENT_HEAD)
        .say(NUMBERS_SAY)
        .say(LIMITS_SAY)
        .say(
            "Each `proposal` starts with its number. Approve the ones the numbers support, that a head or a starling can \
             follow as written and that could better their measure in three features. Turn down the vague ones, the \
             ones that contradict each other and any that crosses the limits. One verdict for each, in its order.",
        );
    look.put(e)
        .items(
            "proposal",
            proposals.iter().enumerate().map(|(n, p)| {
                format!(
                    "{}: {} for {}{}: {} (must better {})",
                    n + 1,
                    p.kind,
                    p.department,
                    if p.setting.is_empty() {
                        String::new()
                    } else {
                        format!(", {}", p.setting)
                    },
                    p.value,
                    p.measure
                )
            }),
        )
        .seal()
}

fn decide_schema(n: usize) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["verdicts"], "properties": {
        "verdicts": {"type": "array", "minItems": n, "maxItems": n, "items": {
            "type": "object", "additionalProperties": false, "required": ["proposal", "approve", "why"],
            "properties": {
                "proposal": {"type": "integer", "minimum": 1, "maximum": n},
                "approve": {"type": "string", "enum": ["yes", "no"]},
                "why": {"type": "string"}}}}}})
}

/// A proposal as it can be kept, or None when a field does not hold: a lever that is not one, a value its setting does
/// not take, or a rule of a department that has enough of them.
fn usable(
    p: Proposal,
    departments: &[String],
    levers: &[(String, String)],
    rules: &[Change],
) -> Option<Proposal> {
    let clip = |t: &str, max| crate::work::clip(&crate::work::notice_part(t), max);
    let mut p = Proposal {
        title: clip(&p.title, TITLE_CHARS),
        why: clip(&p.why, TEXT_CHARS),
        value: clip(&p.value, TEXT_CHARS),
        ..p
    };
    if p.title.is_empty() || p.value.is_empty() || !MEASURES.contains(&p.measure.as_str()) {
        return None;
    }
    if p.kind == "setting" {
        let current = levers.iter().find(|(k, _)| *k == p.setting)?;
        let known = crate::settings::known(&p.setting)?;
        p.department.clear();
        return ((known.valid)(&json!(p.value)) && current.1 != p.value).then_some(p);
    }
    p.kind = "rule".into();
    p.setting.clear();
    let taken = rules
        .iter()
        .filter(|c| c.kind == "rule" && c.state != "undone" && c.department == p.department)
        .count();
    (departments.contains(&p.department) && taken < MAX_RULES).then_some(p)
}

/// The proposals the head approved, by its verdicts.
fn approved(proposals: Vec<Proposal>, verdicts: &Value) -> Vec<Proposal> {
    let list = verdicts["verdicts"].as_array().cloned().unwrap_or_default();
    let yes = |n: usize| {
        list.iter()
            .any(|v| v["proposal"] == json!(n + 1) && v["approve"] == "yes")
    };
    proposals
        .into_iter()
        .enumerate()
        .filter(|(n, _)| yes(*n))
        .map(|(_, p)| p)
        .collect()
}

/// The levers the owner left alone, with their value now.
async fn free_levers<S: crate::api::Store>(
    st: &crate::api::AppState<S>,
    project: i64,
    tried: &[Change],
) -> Vec<(String, String)> {
    let global = st.store.settings(None).await.unwrap_or_default();
    let local = st.store.settings(Some(project)).await.unwrap_or_default();
    let eff = crate::settings::effective(&global, &local);
    // A value one of the cycle's own changes put there is not the owner's.
    let mine = |key: &str, v: &Value| {
        tried
            .iter()
            .any(|c| c.setting == key && c.state != "undone" && json!(c.value) == *v)
    };
    LEVERS
        .iter()
        .filter(|k| !global.iter().any(|(g, _)| g == *k))
        .filter(|k| !local.iter().any(|(l, v)| l == *k && !mine(k, v)))
        .filter(|k| {
            !tried
                .iter()
                .any(|c| c.setting == **k && c.state == "trying")
        })
        .map(|k| {
            let now = crate::pipeline::setting(&eff, k);
            ((*k).to_owned(), now.as_str().unwrap_or_default().to_owned())
        })
        .collect()
}

/// Settle the changes that have had their features: kept when the measure is better than it was, else undone. Gives
/// (kept, undone).
async fn judge<S: crate::api::Store>(st: &crate::api::AppState<S>, project: i64) -> (usize, usize) {
    let (mut kept, mut undone) = (0, 0);
    for c in st.store.changes(project).await.unwrap_or_default() {
        if c.state != "trying" {
            continue;
        }
        let since = st
            .store
            .finished_features(project, c.created_at, 100)
            .await
            .unwrap_or_default();
        if since.len() < FEATURES {
            continue;
        }
        let result = Measures::of(&since[since.len() - FEATURES..]).get(&c.measure);
        let better = result < c.baseline;
        if st
            .store
            .settle_change(project, &c, Some(result), better)
            .await
            .is_ok()
        {
            if better { kept += 1 } else { undone += 1 }
        }
    }
    (kept, undone)
}

/// One look at how the team works: settle what was on trial and, when it is due or the owner asks for it, try something
/// new. The owner is told of what changed.
pub async fn cycle<S: crate::api::Store>(st: &crate::api::AppState<S>, project: i64, asked: bool) {
    // What is on trial is judged when the department works again.
    if !crate::pipeline::department_on(st, project, "improvement").await {
        return;
    }
    let (kept, undone) = judge(st, project).await;
    let since = match st.store.last_cycle(project).await {
        Ok(last) => last.map_or(0, |(at, _)| at),
        Err(_) => return,
    };
    let finished = st
        .store
        .finished_features(project, since, 100)
        .await
        .unwrap_or_default();
    let trouble = st.store.trouble(project, since).await.unwrap_or_default();
    let cause = if asked {
        Some(Cause::Asked)
    } else {
        due(finished.len(), &trouble)
    };
    let mut tried = 0;
    let mut found = String::new();
    if let Some(cause) = cause
        && let Some((words, n)) = think(st, project, cause, &trouble).await
    {
        (found, tried) = (words, n);
    }
    if kept + undone + tried > 0 {
        let body = format!("improved|{tried}|{kept}|{undone}|{found}");
        let posted = st
            .store
            .add_project_notice(project, "improved", &body, &now_ms().to_string())
            .await;
        if let Ok(Some(m)) = posted {
            st.emit("messages", project, json!({"message": m}));
        }
    }
    st.emit("improvement", project, json!({}));
}

/// Two calls: a starling proposes and its head decides. Gives what was found and how many changes go on trial; None when
/// nobody could be asked, so the next feature asks again.
async fn think<S: crate::api::Store>(
    st: &crate::api::AppState<S>,
    project: i64,
    cause: Cause,
    trouble: &Trouble,
) -> Option<(String, usize)> {
    let all = st
        .store
        .finished_features(project, 0, 2 * FEATURES as i64)
        .await
        .ok()?;
    let (last, earlier) = all.split_at(all.len().min(FEATURES));
    if last.is_empty() {
        return None;
    }
    let look = Look {
        now: &Measures::of(last),
        before: &Measures::of(earlier),
        features: last,
        trouble,
    };
    let tried = st.store.changes(project).await.ok()?;
    let levers = free_levers(st, project, &tried).await;
    let departments: Vec<String> = st
        .store
        .departments(project, None)
        .await
        .ok()?
        .into_iter()
        .filter(|d| d.active && !OFF_LIMITS.contains(&d.key.as_str()))
        .map(|d| d.key)
        .collect();
    let eff = text_call::effective(st, project).await;
    let language =
        crate::orders::owner_language(st.store.owner_speaks(project).await.ok().flatten(), &eff);
    let answer = text_call::ask(
        st,
        Ask {
            role: "improver",
            project,
            task: None,
            model: "improver.model",
            effort: "improver.effort",
            schema: propose_schema(&departments, &levers),
            message: propose_message(&look, &tried, &levers, &language),
        },
    )
    .await?;
    let found: String = crate::work::notice_part(answer["found"].as_str().unwrap_or_default())
        .chars()
        .take(TEXT_CHARS)
        .collect();
    let proposals: Vec<Proposal> = answer["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| serde_json::from_value(c.clone()).ok())
        .filter_map(|p| usable(p, &departments, &levers, &tried))
        .take(MAX_CHANGES)
        .collect();
    let changes = if proposals.is_empty() {
        proposals
    } else {
        let verdicts = text_call::ask(
            st,
            Ask {
                role: "head",
                project,
                task: None,
                model: "head.model",
                effort: "head.effort",
                schema: decide_schema(proposals.len()),
                message: decide_message(&look, &proposals),
            },
        )
        .await?;
        approved(proposals, &verdicts)
    };
    st.store
        .open_cycle(project, cause, look.now, &found, &changes)
        .await
        .ok()?;
    Some((found, changes.len()))
}

/// What the owner sees in Team.
pub async fn view<S: ImproveStore>(store: &S, project: i64) -> Result<View, sqlx::Error> {
    let all = store
        .finished_features(project, 0, 2 * FEATURES as i64)
        .await?;
    let (last, earlier) = all.split_at(all.len().min(FEATURES));
    let cycle = store.last_cycle(project).await?;
    let since = cycle.as_ref().map_or(0, |c| c.0);
    let seen = |at: i64| async move {
        let n = store.finished_features(project, at, 100).await?.len();
        Ok::<i64, sqlx::Error>(n.min(FEATURES) as i64)
    };
    let mut changes = Vec::new();
    for change in store.changes(project).await?.into_iter().take(20) {
        let seen = seen(change.created_at).await?;
        changes.push(Tried { change, seen });
    }
    Ok(View {
        now: Measures::of(last),
        before: Measures::of(earlier),
        found: cycle.as_ref().map(|c| c.1.clone()).unwrap_or_default(),
        last: cycle.map(|c| c.0),
        next_in: FEATURES as i64 - seen(since).await?,
        changes,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A piece somebody of the team worked on.
    pub(crate) async fn worked(db: &Sqlite, project: i64, task: i64) {
        sqlx::query(
            "INSERT INTO runs(project_id, task_id, role, provider, model, ok, started_at)
             VALUES (?, ?, 'head', 'claude', 'sonnet', 1, 1)",
        )
        .bind(project)
        .bind(task)
        .execute(&db.pool)
        .await
        .unwrap();
    }
    use crate::db::{NewProject, ProjectStore};
    use crate::work::{NewTask, WorkStore};

    fn feature(cost: f64, orders: i64, passes: i64, returned: i64) -> Feature {
        Feature {
            cost,
            orders,
            passes,
            returned,
            ..Feature::default()
        }
    }

    #[test]
    fn measures_are_averages_per_feature_and_per_order() {
        let m = Measures::of(&[feature(10.0, 2, 4, 1), feature(20.0, 6, 8, 1)]);
        assert_eq!((m.features, m.cost, m.orders), (2, 15.0, 4.0));
        assert_eq!((m.passes, m.returned), (1.5, 25.0));
        assert_eq!(Measures::of(&[]), Measures::default());
        for k in MEASURES {
            assert!(m.get(k) >= 0.0);
        }
    }

    #[test]
    fn a_cycle_is_due_every_three_features_or_after_something_went_wrong() {
        let calm = Trouble::default();
        assert_eq!(due(2, &calm), None);
        assert_eq!(due(3, &calm), Some(Cause::Features));
        let over = Trouble {
            overspent: 1,
            ..Trouble::default()
        };
        assert_eq!(
            due(0, &over),
            None,
            "with nothing finished there is nothing to measure"
        );
        assert_eq!(due(1, &over), Some(Cause::Overspent));
        let failing = |k: &str, n| Trouble {
            overspent: 0,
            outcomes: vec![(k.into(), n)],
        };
        assert_eq!(due(1, &failing("stalled", 1)), Some(Cause::Stalled));
        assert_eq!(due(1, &failing("partial", 2)), None);
        assert_eq!(due(1, &failing("partial", 3)), Some(Cause::RepeatedFault));
    }

    fn rule(value: &str) -> Proposal {
        Proposal {
            title: "Menos encargos".into(),
            why: "Se parte demasiado.".into(),
            kind: "rule".into(),
            department: "engineering".into(),
            setting: String::new(),
            value: value.into(),
            measure: "orders".into(),
        }
    }

    #[test]
    fn only_known_levers_and_rules_of_a_department_are_usable() {
        let departments = ["engineering".to_owned()];
        let levers = [("starling.effort".to_owned(), "high".to_owned())];
        let ok = |p| usable(p, &departments, &levers, &[]).is_some();
        assert!(ok(rule("One order per feature when it fits.")));
        assert!(!ok(rule("  ")));
        let set = |key: &str, value: &str| Proposal {
            kind: "setting".into(),
            setting: key.into(),
            ..rule(value)
        };
        assert!(ok(set("starling.effort", "medium")));
        assert!(!ok(set("starling.effort", "high")), "it has that value now");
        assert!(!ok(set("starling.effort", "enormous")));
        assert!(!ok(set("usage.weekly_cap_percent", "100")), "not a lever");
        for key in LEVERS {
            assert!(crate::settings::known(key).is_some(), "{key}");
        }
        let two = vec![rule("a"), rule("b")];
        let verdicts = json!({"verdicts": [{"proposal": 2, "approve": "yes"}, {"proposal": 1, "approve": "no"}]});
        assert_eq!(approved(two, &verdicts), [rule("b")]);
    }

    #[tokio::test]
    async fn a_change_that_does_not_better_its_measure_is_undone() {
        let (db, dir) = crate::db::tests::store("improve").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = db.create_project(new).await.unwrap().id;
        let setting = Proposal {
            kind: "setting".into(),
            department: String::new(),
            setting: "starling.effort".into(),
            ..rule("low")
        };
        let now = Measures {
            orders: 4.0,
            ..Measures::default()
        };
        db.set_setting(Some(p), "starling.effort", Some(&json!("high")))
            .await
            .unwrap();
        db.open_cycle(
            p,
            Cause::Features,
            &now,
            "Se parte mucho.",
            &[rule("Do less."), setting],
        )
        .await
        .unwrap();
        let stored = |db: Sqlite| async move { db.settings(Some(p)).await.unwrap() };
        assert_eq!(
            stored(db.clone()).await,
            [("starling.effort".to_owned(), json!("low"))]
        );
        assert_eq!(
            db.working_rules(p, "engineering").await.unwrap(),
            ["Do less."]
        );
        assert!(db.working_rules(p, "art").await.unwrap().is_empty());

        // Three features of one order each: the measure got better. The setting is undone all the same, by hand.
        let changes = db.changes(p).await.unwrap();
        let (set, rule) = (&changes[0], &changes[1]);
        assert_eq!((set.baseline, rule.baseline), (4.0, 4.0));
        let task = |t: &str| NewTask {
            title: t.into(),
            ..NewTask::default()
        };
        let ids = db
            .file_tasks(p, "", &[task("A"), task("B"), task("C"), task("D")], false)
            .await
            .unwrap();
        for (n, id) in ids.iter().enumerate() {
            // The last one was closed by hand, with no work of the team in it: it does not count.
            if n < 3 {
                worked(&db, p, *id).await;
            }
            sqlx::query("UPDATE tasks SET state = 'done', state_changed_at = ? WHERE id = ?")
                .bind(now_ms() + 1_000)
                .bind(id)
                .execute(&db.pool)
                .await
                .unwrap();
        }
        let v = view(&db, p).await.unwrap();
        assert_eq!((v.now.features, v.next_in), (3, 0));
        assert_eq!(v.changes.len(), 2);
        assert!(
            v.changes
                .iter()
                .all(|c| c.seen == 3 && c.change.state == "trying")
        );

        db.settle_change(p, set, Some(5.0), false).await.unwrap();
        assert_eq!(
            stored(db.clone()).await,
            [("starling.effort".to_owned(), json!("high"))],
            "it goes back to what it was"
        );
        db.settle_change(p, rule, Some(1.0), true).await.unwrap();
        assert_eq!(
            db.working_rules(p, "engineering").await.unwrap(),
            ["Do less."]
        );
        let (_, kept) = db.change(rule.id).await.unwrap().unwrap();
        assert_eq!((kept.state.as_str(), kept.result), ("kept", Some(1.0)));
        db.settle_change(p, &kept, None, false).await.unwrap();
        assert!(db.working_rules(p, "engineering").await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
