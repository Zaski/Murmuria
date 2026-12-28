//! Communication's starling. A template tells the owner what repeats and costs nothing; what no template can say, the
//! name of a feature and what a finished one brings, is written here in the owner's language.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::db::Sqlite;
use crate::envelope::{Envelope, Sealed};
use crate::pipeline;
use crate::text_call::{self, Ask};
use crate::work::{Task, notice_part};

/// The role its calls are recorded with.
pub const ROLE: &str = "writer";

const TITLE_CHARS: usize = 80;
const TEXT_CHARS: usize = 400;
/// How much of the owner's own words it is shown, to write the way they do.
const SAMPLE_CHARS: usize = 600;
const MAX_ORDERS: usize = 12;
const MAX_TERMS: i64 = 30;

const WRITER: &str = "You are a writer of the Communication department in Murmuria, a studio of AI agents. The owner \
hired the studio and reads its work on cards. You put a piece of work in the owner's words, so that someone who does \
not program knows what it is about at a glance. You do no work, read nothing else and run nothing.";

/// A piece of work as the writer reads it, and what is still to be put in the owner's words.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Piece {
    pub task: i64,
    pub project: i64,
    pub project_name: String,
    /// The team's title, objective and outcome, in English and with the team's terms.
    pub title: String,
    pub objective: String,
    pub outcome: String,
    pub owner_title: String,
    pub owner_summary: String,
    pub owner_result: String,
    /// Murmuria's own project: what is finished is on one of the panel's pages.
    #[sqlx(default)]
    pub own: bool,
    /// The owner's language: of the requests, else of the panel.
    pub language: String,
    /// The owner's own words: the request it comes from, or the last one.
    pub sample: String,
    pub done: bool,
}

impl Piece {
    fn wants_title(&self) -> bool {
        self.owner_title.trim().is_empty()
    }
    fn wants_summary(&self) -> bool {
        self.owner_summary.trim().is_empty()
    }
    fn wants_result(&self) -> bool {
        self.done && self.owner_result.trim().is_empty()
    }
}

/// What the writer is given: the piece, its orders without words for the owner yet, and the owner's terms.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub piece: Piece,
    pub orders: Vec<(i64, String)>,
    pub terms: Vec<(String, String)>,
}

impl Sheet {
    /// Whether everything is written already: then nobody is called.
    pub fn complete(&self) -> bool {
        let p = &self.piece;
        !(p.wants_title() || p.wants_summary() || p.wants_result()) && self.orders.is_empty()
    }
}

/// What the writer wrote, each part absent when it was not asked for.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Written {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub now: Option<String>,
    #[serde(rename = "try")]
    pub how: Option<String>,
    pub screen: Option<String>,
    pub orders: Vec<OrderTitle>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct OrderTitle {
    pub id: i64,
    pub title: String,
}

fn clip(text: &str, max: usize) -> String {
    crate::work::clip(&notice_part(text), max)
}

/// The writer's message: only what is still to be written is asked for.
pub fn message(s: &Sheet) -> Sealed {
    let p = &s.piece;
    let mut e = Envelope::new(WRITER)
        .say(
            "Write in `language`. `owner_words` show how the owner speaks: use the owner's terms. No jargon, no file names, no names of functions, no praise and no promises.",
        )
        .say(text_call::TONE)
        .say("`title`, `objective` and `outcome` are the team's notes on the piece, written for the team.");
    if p.wants_title() {
        e = e.say("title: what the piece is, in at most six words, as the name of a thing and not as an order.");
    }
    if p.wants_summary() {
        e = e.say("summary: one sentence with what the owner will see or be able to do once it is finished.");
    }
    if p.wants_result() {
        e = e.say(
            "now: the piece is finished. One or two sentences with what the owner has now and where to look at it. \
             When nothing changes on screen, say what works differently. Say what `outcome` leaves out or half done. At most 300 characters.",
        );
        e = e.say(
            "try: one short sentence telling the owner how to see it or use it now: where to go and what to do there. \
             Empty when there is nothing to see or try.",
        );
        if p.own {
            e = e.say("screen: the page of Murmuria where it is seen, or none.");
        }
    }
    if !s.orders.is_empty() {
        e = e.say(
            "orders: one title for each `order`, with its number in id, in at most seven words: what it adds.",
        );
    }
    e.data("project", p.project_name.as_str())
        .data("language", p.language.as_str())
        .data("owner_words", p.sample.as_str())
        .data("title", p.title.as_str())
        .data("objective", p.objective.as_str())
        .data("outcome", if p.done { p.outcome.as_str() } else { "" })
        .items("order", s.orders.iter().map(|(id, t)| format!("{id}: {t}")))
        .items("term", s.terms.iter().map(|(t, m)| format!("{t}: {m}")))
        .seal()
}

/// The shape of the answer: a field for each thing asked for, all of them required.
pub fn schema(s: &Sheet) -> Value {
    let text = json!({"type": "string"});
    let mut properties = Map::new();
    for (name, wanted) in [
        ("title", s.piece.wants_title()),
        ("summary", s.piece.wants_summary()),
        ("now", s.piece.wants_result()),
        ("try", s.piece.wants_result()),
    ] {
        if wanted {
            properties.insert(name.into(), text.clone());
        }
    }
    if s.piece.wants_result() && s.piece.own {
        let mut pages = crate::cards::SCREENS.to_vec();
        pages.push("none");
        properties.insert("screen".into(), json!({"type": "string", "enum": pages}));
    }
    if !s.orders.is_empty() {
        let ids: Vec<i64> = s.orders.iter().map(|(id, _)| *id).collect();
        properties.insert(
            "orders".into(),
            json!({"type": "array", "minItems": ids.len(), "maxItems": ids.len(), "items": {
                "type": "object", "additionalProperties": false, "required": ["id", "title"],
                "properties": {"id": {"type": "integer", "enum": ids}, "title": text}}}),
        );
    }
    let required: Vec<String> = properties.keys().cloned().collect();
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": properties})
}

pub trait WriterStore: Send + Sync {
    /// The piece and what it lacks; None when there is no such piece, or it is a work order.
    fn sheet(&self, task: i64) -> impl Future<Output = Result<Option<Sheet>, sqlx::Error>> + Send;
    /// Keep what was written. Words that are there already stay: the owner's own always win.
    fn keep_written(
        &self,
        task: i64,
        w: &Written,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
}

impl WriterStore for Sqlite {
    async fn sheet(&self, task: i64) -> Result<Option<Sheet>, sqlx::Error> {
        let piece: Option<Piece> = sqlx::query_as(
            "SELECT t.id AS task, t.project_id AS project, p.name AS project_name, t.title, t.objective, t.outcome,
                    t.owner_title, t.owner_summary, t.owner_result, t.state = 'done' AS done,
                    coalesce(nullif(r.language, ''),
                      (SELECT language FROM requests WHERE project_id = t.project_id AND language <> ''
                       ORDER BY id DESC LIMIT 1), '') AS language,
                    coalesce(r.original,
                      (SELECT original FROM requests WHERE project_id = t.project_id ORDER BY id DESC LIMIT 1),
                      '') AS sample
             FROM tasks t JOIN projects p ON p.id = t.project_id LEFT JOIN requests r ON r.id = t.request_id
             WHERE t.id = ? AND t.parent_id IS NULL",
        )
        .bind(task)
        .fetch_optional(&self.pool)
        .await?;
        let Some(mut piece) = piece else {
            return Ok(None);
        };
        piece.sample = piece.sample.chars().take(SAMPLE_CHARS).collect();
        let orders = sqlx::query_as(
            "SELECT id, title FROM tasks WHERE parent_id = ? AND trim(owner_title) = '' AND state <> 'cancelled'
             ORDER BY id LIMIT ?",
        )
        .bind(task)
        .bind(MAX_ORDERS as i64)
        .fetch_all(&self.pool)
        .await?;
        let terms = sqlx::query_as(
            "SELECT term, meaning FROM glossary WHERE project_id = ? ORDER BY uses DESC, id LIMIT ?",
        )
        .bind(piece.project)
        .bind(MAX_TERMS)
        .fetch_all(&self.pool)
        .await?;
        Ok(Some(Sheet {
            piece,
            orders,
            terms,
        }))
    }

    async fn keep_written(&self, task: i64, w: &Written) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let part = |t: &Option<String>, max| clip(t.as_deref().unwrap_or_default(), max);
        sqlx::query(
            "UPDATE tasks SET owner_title = iif(trim(owner_title) = '', ?2, owner_title),
                              owner_summary = iif(trim(owner_summary) = '', ?3, owner_summary),
                              owner_result = iif(trim(owner_result) = '', ?4, owner_result),
                              owner_try = iif(trim(owner_try) = '', ?5, owner_try),
                              owner_screen = iif(owner_screen = '', ?6, owner_screen)
             WHERE id = ?1",
        )
        .bind(task)
        .bind(part(&w.title, TITLE_CHARS))
        .bind(part(&w.summary, TEXT_CHARS))
        .bind(part(&w.now, TEXT_CHARS))
        .bind(part(&w.how, TEXT_CHARS))
        .bind(
            w.screen
                .as_deref()
                .filter(|s| crate::cards::SCREENS.contains(s))
                .unwrap_or_default(),
        )
        .execute(&mut *tx)
        .await?;
        for o in &w.orders {
            sqlx::query(
                "UPDATE tasks SET owner_title = ? WHERE id = ? AND parent_id = ? AND trim(owner_title) = ''",
            )
            .bind(clip(&o.title, TITLE_CHARS))
            .bind(o.id)
            .bind(task)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }
}

/// The name of a task as the owner knows it, made safe for a notice.
pub fn shown_title(t: &Task) -> String {
    notice_part(if t.owner_title.trim().is_empty() {
        &t.title
    } else {
        &t.owner_title
    })
}

/// Put in the owner's words what a piece still lacks. Nothing here changes the work: with no usage left, no model or a
/// failed call, the team's own words stay on the card.
pub async fn write<S: crate::api::Store>(st: &crate::api::AppState<S>, task: i64) {
    let Ok(Some(mut sheet)) = st.store.sheet(task).await else {
        return;
    };
    if sheet.complete() {
        return;
    }
    let project = sheet.piece.project;
    sheet.piece.own = crate::self_update::is_own(st, project).await;
    let eff = text_call::effective(st, project).await;
    let known = std::mem::take(&mut sheet.piece.language);
    sheet.piece.language = crate::orders::owner_language(Some(known), &eff);
    let ask = Ask {
        role: ROLE,
        project,
        task: Some(task),
        model: "writer.model",
        effort: "writer.effort",
        schema: schema(&sheet),
        message: message(&sheet),
    };
    let Some(answer) = text_call::ask(st, ask).await else {
        return;
    };
    if let Ok(w) = serde_json::from_value::<Written>(answer)
        && st.store.keep_written(task, &w).await.is_ok()
    {
        st.emit("tasks", project, json!({}));
    }
}

/// Tell the owner a piece is finished: with what it brings when the writer could say it, else with the template.
pub async fn tell_finished<S: crate::api::Store>(
    st: &crate::api::AppState<S>,
    piece: &Task,
    template: impl FnOnce(&str) -> String,
) {
    write(st, piece.id).await;
    let now = st.store.task(piece.id).await.ok().flatten();
    let now = now.as_ref().unwrap_or(piece);
    let title = shown_title(now);
    let body = if now.owner_result.trim().is_empty() {
        template(&title)
    } else {
        format!(
            "told|{}|{title}|{}",
            piece.id,
            notice_part(&now.owner_result)
        )
    };
    pipeline::task_notice(st, piece.project_id, piece.id, body, &piece.outcome).await;
    crate::upkeep::after_feature(st, piece.project_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(done: bool) -> Sheet {
        Sheet {
            piece: Piece {
                task: 7,
                title: "Outage gate".into(),
                objective: "Follow usage.when_out".into(),
                outcome: "TECHNICAL-OUTCOME".into(),
                language: "es".into(),
                sample: "Quiero elegir qué pasa".into(),
                done,
                ..Default::default()
            },
            orders: vec![(8, "Add the setting".into())],
            terms: vec![("Vigía".into(), "guards the repositories".into())],
        }
    }

    #[test]
    fn only_what_is_missing_is_asked_for() {
        let mut s = sheet(false);
        assert_eq!(
            schema(&s)["required"],
            json!(["orders", "summary", "title"])
        );
        assert_eq!(
            schema(&s)["properties"]["orders"]["items"]["properties"]["id"]["enum"],
            json!([8])
        );
        assert!(
            !message(&s).text().contains("TECHNICAL-OUTCOME"),
            "nothing is finished yet"
        );
        s.piece.done = true;
        s.piece.owner_title = "Qué hacer sin uso".into();
        s.piece.owner_summary = "Eliges tú.".into();
        s.orders.clear();
        assert_eq!(schema(&s)["required"], json!(["now", "try"]));
        assert!(message(&s).text().contains("TECHNICAL-OUTCOME"));
        assert!(!message(&s).text().contains("screen:"));
        s.piece.own = true;
        assert_eq!(schema(&s)["required"], json!(["now", "screen", "try"]));
        assert!(message(&s).text().contains("screen:"));
        assert!(!s.complete());
        s.piece.owner_result = "Ya puedes elegirlo en Ajustes.".into();
        assert!(s.complete());
    }

    #[tokio::test]
    async fn the_words_already_there_stay() {
        use crate::db::{NewProject, ProjectStore};
        use crate::pipeline::PipelineStore;
        use crate::work::{NewTask, WorkStore};
        let (db, dir) = crate::db::tests::store("writer-words").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = db.create_project(new).await.unwrap().id;
        let task = NewTask {
            title: "Outage gate".into(),
            ..NewTask::default()
        };
        let t = db.file_tasks(p, "", &[task], false).await.unwrap()[0];
        sqlx::query("UPDATE tasks SET owner_title = 'Mi nombre' WHERE id = ?")
            .bind(t)
            .execute(&db.pool)
            .await
            .unwrap();
        let w = Written {
            title: Some("Otro nombre".into()),
            summary: Some("Eliges | tú.\nSiempre.".into()),
            how: Some("Entra en Ajustes.".into()),
            screen: Some("none".into()),
            ..Written::default()
        };
        db.keep_written(t, &w).await.unwrap();
        let s = db.sheet(t).await.unwrap().unwrap();
        assert_eq!(s.piece.owner_title, "Mi nombre");
        assert_eq!(s.piece.owner_summary, "Eliges / tú. Siempre.");
        let kept = db.task(t).await.unwrap().unwrap();
        assert_eq!(
            (kept.owner_try.as_str(), kept.owner_screen.as_str()),
            ("Entra en Ajustes.", "")
        );
        assert!(s.complete());
        let _ = std::fs::remove_dir_all(dir);
    }
}
