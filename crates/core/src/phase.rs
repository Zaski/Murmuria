//! The phase of a project. A prototype gets features the owner can see and use, soon and at little cost; a product gets
//! every order reviewed, tested and documented. The phase is the setting `project.phase`, and a piece may have its
//! own. Vigía, the vetoes, the caps and the copies of the owner's data are the same in both.

use std::future::Future;

use serde::Serialize;

use crate::db::{Sqlite, now_ms};
use crate::settings::Effective;
use crate::visto::{Lens, VistoOut};
use crate::work::{NewBacklog, Task, WorkStore};

pub const KEY: &str = "project.phase";
pub const PHASES: &[&str] = &["prototype", "product"];

/// The most work orders a head writes for one piece of a prototype.
pub const PROTOTYPE_ORDERS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    Prototype,
    #[default]
    Product,
}

impl Phase {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "prototype" => Some(Self::Prototype),
            "product" => Some(Self::Product),
            _ => None,
        }
    }

    /// The phase a piece is worked in: its own when it has one, else its project's.
    pub fn of(eff: &[Effective], piece: &Task) -> Self {
        Self::parse(&piece.phase).unwrap_or_else(|| Self::of_project(eff))
    }

    pub fn of_project(eff: &[Effective]) -> Self {
        crate::pipeline::setting(eff, KEY)
            .as_str()
            .and_then(Self::parse)
            .unwrap_or_default()
    }

    pub fn is_prototype(self) -> bool {
        self == Self::Prototype
    }

    /// The most orders a head may write for a piece.
    pub fn max_orders(self) -> usize {
        match self {
            Self::Prototype => PROTOTYPE_ORDERS,
            Self::Product => crate::orders::fit::MAX_ORDERS,
        }
    }
}

/// What Rumbo is told when the project is a prototype.
pub const RUMBO_SAY: &str = "This project is a prototype. Each task is a feature the owner will see or use when it is \
    done, cut so that its department finishes it in at most 3 work orders. Plan only what the request needs to work \
    and be seen: no tasks only for tests, documentation, clean-up or later extras.";

/// What a head is told when its piece is part of a prototype.
pub const HEAD_SAY: &str = "This project is a prototype: what counts is that the user can see each feature and use it \
    soon, at little cost. Write at most 3 orders for the piece, and one when one is enough. Each order is a slice \
    the user could see or use by itself: it covers the server and the screen of that slice, never one layer alone. \
    Every order starts on `starling_default`; a round that fails moves it up a model by itself. Write no order only \
    for tests, documentation, clean-up or extras nobody asked for. The last order edits the project and leaves the \
    piece whole, because Quality then reviews the whole piece once. Keep each `what` short: the goal, the behaviour \
    wanted, the files that matter and what must not change. The starling reads the code itself, so never explain it.";

/// What a starling is told when its order is part of a prototype.
pub const STARLING_SAY: &str = "This project is a prototype: make the order work and be seen, the simplest way that \
    holds. Write tests only for what could lose data, spend money or leak something; run the ones that exist for what \
    you touched. Write no documentation. Everything you simplified, left out or fixed to one value goes in \
    `shortcuts`, one line each, saying what is missing; never hide one.";

/// What Visto is told when the project is a prototype: it reads a whole piece at once.
pub const VISTO_SAY: &str = "This project is a prototype, and this is the only review of a whole feature. Serious means \
    that it does not work, misleads the user, loses data, spends money or is unsafe. Order inside the code, missing \
    tests and missing documentation are minor here.";

/// In a prototype only what fails, misleads or is unsafe goes back to a starling: what the lenses on order and speed
/// find is noted for later.
pub fn ease(outs: &mut [(Lens, VistoOut)]) {
    for (lens, out) in outs {
        for (severity, ..) in &mut out.findings {
            let noted = match lens {
                Lens::CleanCode => true,
                Lens::Performance => severity != "blocking",
                Lens::FreshEyes | Lens::Security => false,
            };
            if noted {
                *severity = "minor".to_owned();
            }
        }
    }
}

/// A shortcut a starling took in a prototype and said so.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Shortcut {
    pub id: i64,
    pub task_id: i64,
    /// The piece it belongs to: its own title is what the owner knows it by.
    pub piece_id: i64,
    pub piece: String,
    pub text: String,
    pub created_at: i64,
}

pub trait PhaseStore: Clone + Send + Sync + 'static {
    /// Give a piece a phase of its own, or take it away with an empty one. False when there is no such piece.
    fn set_task_phase(
        &self,
        piece: i64,
        phase: &str,
    ) -> impl Future<Output = Result<bool, sqlx::Error>> + Send;
    /// Keep the shortcuts an order took; one it already said is kept once.
    fn add_shortcuts(
        &self,
        project: i64,
        task: i64,
        texts: &[String],
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send;
    /// The project's shortcuts still open, by piece.
    fn shortcuts(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Vec<Shortcut>, sqlx::Error>> + Send;
    /// Turn every open shortcut into work: one backlog entry per piece. Returns how many entries were written.
    fn plan_shortcuts(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<usize, sqlx::Error>> + Send;
}

impl PhaseStore for Sqlite {
    async fn set_task_phase(&self, piece: i64, phase: &str) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE tasks SET phase = ?, updated_at = ? WHERE id = ? AND parent_id IS NULL",
        )
        .bind(phase)
        .bind(now_ms())
        .bind(piece)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    async fn add_shortcuts(
        &self,
        project: i64,
        task: i64,
        texts: &[String],
    ) -> Result<(), sqlx::Error> {
        for t in texts.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            sqlx::query(
                "INSERT INTO shortcuts(project_id, task_id, text, created_at) VALUES (?, ?, ?, ?)
                 ON CONFLICT(task_id, text) DO NOTHING",
            )
            .bind(project)
            .bind(task)
            .bind(t)
            .bind(now_ms())
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    async fn shortcuts(&self, project: i64) -> Result<Vec<Shortcut>, sqlx::Error> {
        sqlx::query_as(
            "SELECT s.id, s.task_id, p.id AS piece_id, p.title AS piece, s.text, s.created_at
             FROM shortcuts s JOIN tasks t ON t.id = s.task_id JOIN tasks p ON p.id = coalesce(t.parent_id, t.id)
             WHERE s.project_id = ? AND s.state = 'open' ORDER BY p.id, s.id",
        )
        .bind(project)
        .fetch_all(&self.pool)
        .await
    }

    async fn plan_shortcuts(&self, project: i64) -> Result<usize, sqlx::Error> {
        let open = self.shortcuts(project).await?;
        let mut entries = 0;
        for piece in open.chunk_by(|a, b| a.piece_id == b.piece_id) {
            let Some(first) = piece.first() else { continue };
            let list: Vec<String> = piece.iter().map(|s| format!("- {}", s.text)).collect();
            let entry = NewBacklog {
                department: String::new(),
                kind: "improvement".into(),
                title: first.piece.clone(),
                details: format!(
                    "Shortcuts taken while it was a prototype:\n{}",
                    list.join("\n")
                ),
                trigger_note: String::new(),
            };
            self.add_backlog(project, entry, "starling", "open").await?;
            entries += 1;
            for s in piece {
                sqlx::query("UPDATE shortcuts SET state = 'planned' WHERE id = ?")
                    .bind(s.id)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::store;
    use crate::db::{NewProject, ProjectStore};
    use crate::pipeline::PipelineStore;
    use crate::work::NewTask;
    use serde_json::json;

    fn eff(phase: &str) -> Vec<Effective> {
        crate::settings::effective(&[(KEY.to_owned(), json!(phase))], &[])
    }

    #[test]
    fn a_piece_has_its_projects_phase_unless_it_has_its_own() {
        let mut piece = Task::default();
        assert_eq!(Phase::of(&eff("prototype"), &piece), Phase::Prototype);
        assert_eq!(Phase::of(&eff("product"), &piece), Phase::Product);
        piece.phase = "product".into();
        assert_eq!(Phase::of(&eff("prototype"), &piece), Phase::Product);
    }

    #[test]
    fn a_prototype_notes_order_and_speed_and_returns_what_fails() {
        let out = |severity: &str| VistoOut {
            findings: vec![(severity.into(), "x".into(), "a:1".into())],
            ..VistoOut::default()
        };
        let mut outs = vec![
            (Lens::FreshEyes, out("major")),
            (Lens::Performance, out("major")),
            (Lens::Performance, out("blocking")),
            (Lens::CleanCode, out("blocking")),
            (Lens::Security, out("major")),
        ];
        ease(&mut outs);
        let kept: Vec<&str> = outs.iter().map(|(_, o)| o.findings[0].0.as_str()).collect();
        assert_eq!(kept, ["major", "minor", "blocking", "minor", "major"]);
    }

    #[tokio::test]
    async fn becoming_a_product_turns_shortcuts_into_one_entry_per_piece() {
        let (s, dir) = store("phase-shortcuts").await;
        let new = NewProject {
            name: "p".into(),
            description: String::new(),
            folder: None,
        };
        let p = s.create_project(new).await.unwrap().id;
        let task = |title: &str| NewTask {
            title: title.into(),
            ..NewTask::default()
        };
        let tasks = [task("Search"), task("Export")];
        let ids = s.file_tasks(p, "", &tasks, false).await.unwrap();
        let said = [
            "No paging".to_owned(),
            " ".to_owned(),
            "Only CSV".to_owned(),
        ];
        s.add_shortcuts(p, ids[0], &said).await.unwrap();
        s.add_shortcuts(p, ids[0], &said[..1]).await.unwrap();
        s.add_shortcuts(p, ids[1], &said[2..]).await.unwrap();
        assert!(s.set_task_phase(ids[0], "product").await.unwrap());
        assert!(!s.set_task_phase(9999, "product").await.unwrap());
        assert_eq!(s.task(ids[0]).await.unwrap().unwrap().phase, "product");
        assert_eq!(s.shortcuts(p).await.unwrap().len(), 3);
        assert_eq!(s.plan_shortcuts(p).await.unwrap(), 2);
        assert!(s.shortcuts(p).await.unwrap().is_empty());
        assert_eq!(s.plan_shortcuts(p).await.unwrap(), 0);
        let entries = s.backlog(p).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|e| e.title == "Search"
            && e.details.contains("- No paging\n- Only CSV")
            && e.state == "open"));
        s.pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
