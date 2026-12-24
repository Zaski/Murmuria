//! A real local run, end to end: the builder role on a local model through the Claude CLI and a running Ollama,
//! in a Git repository, writing a file. It skips, saying why, when the CLI or Ollama is missing, Ollama is too old,
//! or the model is not pulled yet; MURMURIA_SKIP_LIVE_OLLAMA=1 skips it on purpose. It takes minutes: the model
//! loads and works on this computer.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use murmuria_core::claude::{Procs, find_claude};
use murmuria_core::ollama::{MIN_VERSION, Readiness};
use murmuria_core::pipeline::{BuildInput, ClaudeWorker, IDLE_TIMEOUT, Worker};
use murmuria_core::runner::Models;
use murmuria_core::work::Task;

const MODEL: &str = "qwen3.8:27b";
const TEXT: &str = "hello from a local starling";

/// Say why the test does not run, past the test harness's capture.
fn skip(why: &str) {
    let _ = writeln!(std::io::stderr(), "skipped: {why}");
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}");
}

#[tokio::test]
async fn a_builder_on_a_local_model_writes_the_file_it_was_asked_for() {
    if std::env::var("MURMURIA_SKIP_LIVE_OLLAMA").is_ok_and(|v| v == "1") {
        return skip("MURMURIA_SKIP_LIVE_OLLAMA=1");
    }
    let Some(claude) = find_claude() else {
        return skip("the Claude Code CLI is not installed");
    };
    let data = std::env::temp_dir().join(format!("murmuria-live-ollama-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    // Nothing is written in the data folder until the call: a skip leaves nothing behind.
    let models = Arc::new(Models::new(&data, Some(claude.clone())));
    match models.ollama.readiness(MODEL).await {
        Readiness::Ready { .. } => {}
        Readiness::Down => {
            return skip(&format!(
                "Ollama is not answering at {}; start it to run this test",
                models.ollama.url
            ));
        }
        Readiness::TooOld(v) => {
            return skip(&format!("Ollama {v} is older than {MIN_VERSION}"));
        }
        Readiness::Downloading => return skip(&format!("{MODEL} is still downloading")),
        Readiness::Missing => {
            return skip(&format!("{MODEL} is not pulled: run `ollama pull {MODEL}`"));
        }
    }
    let repo = data.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Test"],
        vec!["config", "user.email", "test@example.com"],
        vec!["config", "commit.gpgsign", "false"],
        vec!["config", "core.hooksPath", ".no-hooks"],
    ] {
        git(&repo, &args);
    }
    std::fs::write(repo.join("README.md"), "Live test\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "Start"]);

    let worker = ClaudeWorker {
        exe: Some(claude),
        procs: Procs::default(),
        build_timeout: Duration::from_secs(30 * 60),
        review_timeout: Duration::from_secs(10 * 60),
        idle_timeout: IDLE_TIMEOUT,
        target_root: data.join("target"),
        models,
    };
    let task = Task {
        id: 4801,
        project_id: 1,
        title: "Say hello".into(),
        objective: format!(
            "Create a file named hello.txt in the project folder containing exactly this line: {TEXT}"
        ),
        done_when: format!("hello.txt exists and holds only `{TEXT}`."),
        size: "small".into(),
        ..Default::default()
    };
    let out = worker
        .build(BuildInput {
            project_name: "Live".into(),
            task,
            cwd: repo.clone(),
            git: true,
            model: format!("ollama:{MODEL}"),
            installs: "never".into(),
            ..Default::default()
        })
        .await;
    let log = std::fs::read_to_string(data.join("logs").join("agents").join("t4801.log"))
        .unwrap_or_default();
    let out = match out {
        Ok(o) => o,
        Err(e) => panic!("the local build failed: {e:?}\nlog:\n{log}"),
    };
    let written = std::fs::read_to_string(repo.join("hello.txt")).unwrap_or_default();
    assert_eq!(
        written.trim(),
        TEXT,
        "summary: {}\nlog:\n{log}",
        out.summary
    );
    assert_eq!(out.reply.cost_usd, 0.0, "a local run costs nothing");
    assert_eq!(out.reply.model, MODEL);
    assert!(
        log.starts_with(&format!("== builder for task 4801 (ollama {MODEL}) at ")),
        "{log}"
    );
    assert!(log.lines().count() > 2, "the CLI's output is in the log");
    let _ = writeln!(
        std::io::stderr(),
        "local build: {} ({} ms)",
        out.summary,
        out.reply.duration_ms
    );
    let _ = std::fs::remove_dir_all(&data);
}
