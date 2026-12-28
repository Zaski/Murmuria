//! The core's process. The guardian starts it. It serves the API on 127.0.0.1 only, on the port it had last time
//! (or one the system picks) unless MURMURIA_PORT names one, and writes `core.json` (port and process id) in the data folder so the guardian
//! and the interface can find it. The file is removed when the core stops. It also serves the interface: from
//! MURMURIA_UI if set, else from a `ui` folder next to the core (an installed copy), else from the interface's build
//! next to the sources (development). With `--try` it only opens its data folder, finds the interface and ends: how a new
//! version is tried before it takes the place of this one.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use murmuria_core::drafts::DraftStore;
use murmuria_core::lead::{ClaudeLead, find_claude};
use murmuria_core::work::WorkStore;
use murmuria_core::{api, db, drafts, pipeline};
use tower_http::services::{ServeDir, ServeFile};

fn ui_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MURMURIA_UI") {
        return PathBuf::from(dir);
    }
    let installed = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("ui")))
        .filter(|d| d.join("index.html").is_file());
    installed.unwrap_or_else(|| {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../ui/apps/panel/dist"
        ))
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let data = murmuria_platform::data_dir();
    if let Err(e) = std::fs::create_dir_all(&data) {
        eprintln!("murmuria-core: cannot create the data folder: {e}");
        return ExitCode::from(2);
    }
    // Before anything else touches the data: never two cores on the same folder.
    let _lock = match murmuria_core::instance::hold(&data) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("murmuria-core: another core is already running on this data folder");
            return ExitCode::from(murmuria_core::instance::CORE_ALREADY_RUNNING);
        }
        Err(e) => {
            eprintln!("murmuria-core: cannot lock the data folder: {e}");
            return ExitCode::from(2);
        }
    };
    let pool = match db::open(&data.join("murmuria.db")).await {
        Ok(pool) => pool,
        Err(e) => {
            eprintln!("murmuria-core: cannot open the database: {e}");
            return ExitCode::from(2);
        }
    };
    let fixed: Option<u16> = std::env::var("MURMURIA_PORT")
        .ok()
        .and_then(|p| p.parse().ok());
    let listener = match murmuria_core::instance::listen(&data, fixed).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("murmuria-core: cannot listen: {e}");
            return ExitCode::from(2);
        }
    };
    if std::env::args().nth(1).as_deref() == Some(murmuria_core::self_update::TRY) {
        if ui_dir().join("index.html").is_file() {
            return ExitCode::SUCCESS;
        }
        eprintln!("murmuria-core: the interface is missing");
        return ExitCode::from(2);
    }
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let runtime = data.join("core.json");
    let info = serde_json::json!({"port": port, "pid": std::process::id()});
    if let Err(e) = std::fs::write(&runtime, info.to_string()) {
        eprintln!("murmuria-core: cannot write core.json: {e}");
    }
    murmuria_core::steps::note(format!(
        "murmuria-core {} on http://127.0.0.1:{port}",
        env!("CARGO_PKG_VERSION")
    ));
    murmuria_core::steps::watch();
    let claude = find_claude();
    if claude.is_none() {
        eprintln!(
            "murmuria-core: the Claude Code CLI was not found; the lead cannot answer until it is installed"
        );
    }
    let procs = murmuria_core::claude::Procs::default();
    // One set of providers and models: the lead and the pipeline share its single local-model slot.
    let models = Arc::new(murmuria_core::runner::Models::new(&data, claude.clone()));
    let lead = ClaudeLead {
        exe: claude.clone(),
        scratch: data.join("scratch"),
        timeout: Duration::from_secs(20 * 60),
        procs: procs.clone(),
        models: models.clone(),
    };
    let director = murmuria_core::direction::ClaudeDirector {
        exe: claude.clone(),
        scratch: data.join("scratch"),
        timeout: Duration::from_secs(15 * 60),
        procs: procs.clone(),
        models: models.clone(),
    };
    let builds = Arc::new(murmuria_core::builds::Builds::new(data.join("target")));
    let worker = pipeline::ClaudeWorker {
        exe: claude,
        procs: procs.clone(),
        build_timeout: Duration::from_secs(45 * 60),
        review_timeout: Duration::from_secs(20 * 60),
        idle_timeout: pipeline::IDLE_TIMEOUT,
        builds: builds.clone(),
        models: models.clone(),
    };
    // A copy of the database a day, checked every hour, so a bad day never costs more than a day.
    {
        let pool = pool.clone();
        let backups = data.join("backups");
        tokio::spawn(async move {
            loop {
                if let Err(e) = db::backup_daily(&pool, &backups).await {
                    murmuria_core::steps::note(format!("daily database copy failed: {e}"));
                }
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        });
    }
    // Every agent call is held to the owner's vetoes, whoever makes it.
    models.set_veto_source(Arc::new(murmuria_core::vigia_judge::StoreVetoes(
        db::Sqlite { pool: pool.clone() },
    )));
    let state = api::AppState::new(db::Sqlite { pool: pool.clone() }, Arc::new(lead))
        .with_pipeline(
            pipeline::Pipeline::new(Arc::new(worker), procs.clone(), data.join("worktrees"))
                .with_memory(murmuria_core::memory::Watch::system())
                .with_builds(builds),
        )
        .with_director(Arc::new(director))
        .with_models(models);
    // Under the hold for extra usage, a Claude call goes on only for a project the owner armed.
    state
        .models
        .set_claude_gate(Arc::new(murmuria_core::outage::extra::Gate(state.clone())));
    pipeline::spawn(state.clone());
    // While Claude's limit is in force nothing calls it: a small check looks for a reset used meanwhile.
    murmuria_core::resets::spawn_probe(state.clone());
    let pipeline = state.pipeline.clone();
    // Requests Project direction had not planned yet when Murmuria stopped.
    murmuria_core::direction::resume(&state).await;
    // Drafts the lead had not written yet when Murmuria stopped.
    for project in state.store.draft_projects().await.unwrap_or_default() {
        drafts::spawn_writer(state.clone(), project);
    }
    // Branches whose work is already in the base branch (a task merged by hand, one left by a crash) are deleted.
    {
        let state = state.clone();
        tokio::spawn(async move { murmuria_core::integrate::sweep_all(&state).await });
    }
    // Answers that were pending when Murmuria stopped.
    for project in state
        .store
        .projects_waiting_for_the_lead()
        .await
        .unwrap_or_default()
    {
        api::spawn_lead(state.clone(), project);
    }
    let leave = Arc::new(tokio::sync::Notify::new());
    murmuria_core::self_update::spawn(state.clone(), leave.clone());
    let ui = ui_dir();
    let app = api::router(state)
        .fallback_service(ServeDir::new(&ui).fallback(ServeFile::new(ui.join("index.html"))));
    let stop = async move {
        let _ = tokio::signal::ctrl_c().await;
        pipeline.close();
    };
    // Leaving for a new version waits for no open page: they load again from it.
    let mut updating = false;
    let result = tokio::select! {
        served = axum::serve(listener, app).with_graceful_shutdown(stop) => served,
        () = leave.notified() => {
            updating = true;
            Ok(())
        }
    };
    // Nothing keeps running after the core: its agents stop with it.
    murmuria_core::claude::kill_all(&procs);
    let _ = std::fs::remove_file(&runtime);
    if updating {
        // The guardian copies the database next: nothing of it stays behind in its log.
        let _ = tokio::time::timeout(Duration::from_secs(10), pool.close()).await;
        murmuria_core::steps::note("leaving for the new version");
        return ExitCode::from(murmuria_platform::UPDATE_READY);
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("murmuria-core: the server stopped: {e}");
            ExitCode::from(1)
        }
    }
}
