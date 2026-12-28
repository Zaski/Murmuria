//! Murmuria's guardian (records 0001 and 0003): a Tauri 2 app that owns the tray icon, so Murmuria never runs
//! unseen, the panic button (tray and Ctrl+Alt+Shift+M), the resource guard, the tree of every process Murmuria
//! starts and the window that shows the panel the core serves. When the guardian exits or crashes, all of them die.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod texts;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use murmuria_platform::processes;
use murmuria_platform::update::{CAN_SWAP, COMMIT, Failure, Update};
use murmuria_supervisor::panic::{Panic, PanicAction};
use murmuria_supervisor::resources::{GuardAction, ResourceGuard, Work};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use texts::{Lang, MENU, Texts, texts};

/// How often the resource guard looks at memory.
const TICK: Duration = Duration::from_secs(5);
/// How often the tray asks the core for the panel's language.
const LANGUAGE_TICK: Duration = Duration::from_secs(1);
const TRAY: &str = "guardian";

#[derive(Default)]
struct State {
    panic: Panic,
    guard: ResourceGuard,
    /// When each piece of work was first seen, so the guard can freeze the newest first.
    seen: HashMap<u32, Instant>,
    /// What panic froze, to resume it.
    panic_frozen: Vec<u32>,
}

struct CoreSlot {
    child: Option<Child>,
    /// When a core found another one running on the same data, the next try waits until then.
    retry_at: Option<Instant>,
    /// When this core started, and how many looks in a row it has not answered.
    started: Instant,
    misses: u32,
}

impl Default for CoreSlot {
    fn default() -> Self {
        Self {
            child: None,
            retry_at: None,
            started: Instant::now(),
            misses: 0,
        }
    }
}

/// Looks without an answer (one per tick) before a live but silent core is stopped and started again.
const HEALTH_MISSES: u32 = 12;

struct Guardian {
    state: Mutex<State>,
    texts: Mutex<&'static Texts>,
    /// The core, started as a child and started again if it dies; panic and the guard act on its work, never on it.
    core: Mutex<CoreSlot>,
    /// The tray menu's items (separators left out), relabelled in place when the language changes.
    items: Vec<MenuItem<Wry>>,
}

impl Guardian {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn texts(&self) -> &'static Texts {
        *self.texts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Words of a new language on the menu, now; true when the language changed.
    fn set_texts(&self, t: &'static Texts) -> bool {
        {
            let mut current = self.texts.lock().unwrap_or_else(|e| e.into_inner());
            if std::ptr::eq(*current, t) {
                return false;
            }
            *current = t;
        }
        for (id, label) in t.menu_labels() {
            if let Some(item) = self.item(id) {
                let _ = item.set_text(label);
            }
        }
        true
    }

    fn item(&self, id: &str) -> Option<&MenuItem<Wry>> {
        self.items.iter().find(|i| i.id().as_ref() == id)
    }

    /// Greys a tray menu item out, or back in.
    fn enable(&self, id: &str, on: bool) {
        if let Some(item) = self.item(id) {
            let _ = item.set_enabled(on);
        }
    }

    /// Locks taken together are always taken state first, then core.
    fn core(&self) -> MutexGuard<'_, CoreSlot> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn core_pid(&self) -> Option<u32> {
        self.core().child.as_ref().map(Child::id)
    }

    /// The core and the guardian's own window (its web view's processes): panic and the guard never touch them.
    fn keep(&self) -> Vec<u32> {
        let core = self.core_pid();
        let under_core = core.map(processes::descendants).unwrap_or_default();
        let mut keep: Vec<u32> = core.into_iter().collect();
        keep.extend(
            processes::descendants(std::process::id())
                .into_iter()
                .filter(|p| Some(*p) != core && !under_core.contains(p)),
        );
        keep
    }

    /// Everything Murmuria started except the core: what panic acts on.
    fn work_pids(&self) -> Vec<u32> {
        let keep = self.keep();
        processes::contained()
            .into_iter()
            .filter(|p| !keep.contains(p))
            .collect()
    }
}

/// A piece of work and everything below it.
fn tree(pid: u32) -> Vec<u32> {
    let mut all = vec![pid];
    all.extend(processes::descendants(pid));
    all
}

fn set_tooltip(app: &AppHandle, text: &str) {
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(text));
    }
}

/// First press freezes everything Murmuria started; a second press within 10 s kills it.
fn press_panic(app: &AppHandle) {
    let g = app.state::<Guardian>();
    let mut s = g.lock();
    let work = g.work_pids();
    match s.panic.press(Instant::now()) {
        PanicAction::FreezeAll => {
            processes::freeze(&work);
            s.panic_frozen = work;
            g.enable("resume", true);
            set_tooltip(app, g.texts().frozen);
        }
        PanicAction::KillAll => {
            // The core stops taking tasks first, so nothing starts again behind the kill.
            let _ = core_request("POST", "/api/panic");
            processes::kill_all(&work, &g.keep());
            s.panic_frozen.clear();
            let mode = s.guard.mode;
            s.guard = ResourceGuard::default(); // what was frozen is gone
            s.guard.mode = mode;
            g.enable("resume", false);
            set_tooltip(app, g.texts().killed);
        }
    }
}

fn resume_after_panic(app: &AppHandle) {
    let g = app.state::<Guardian>();
    let mut s = g.lock();
    processes::resume(&s.panic_frozen);
    s.panic_frozen.clear();
    s.panic.resume();
    g.enable("resume", false);
    set_tooltip(app, g.texts().idle);
}

fn postpone(app: &AppHandle) {
    let g = app.state::<Guardian>();
    g.lock().guard.postpone(Instant::now());
}

/// One look at memory. The pieces of work are the core's children, each with its own tree.
fn tick(app: &AppHandle) {
    keep_core_alive(app);
    watch_health(app);
    let g = app.state::<Guardian>();
    let mut s = g.lock();
    if s.panic.is_active() {
        return; // panic owns everything until the user resumes
    }
    let now = Instant::now();
    let roots = g.core_pid().map(processes::children).unwrap_or_default();
    s.seen.retain(|p, _| roots.contains(p));
    let work: Vec<Work> = roots
        .iter()
        .map(|p| Work {
            id: u64::from(*p),
            started: *s.seen.entry(*p).or_insert(now),
            bytes: processes::memory_of(&tree(*p)),
        })
        .collect();
    let mem = murmuria_supervisor::read_memory();
    for action in s.guard.check(now, mem, &work) {
        match action {
            GuardAction::Freeze(id) => {
                processes::freeze(&tree(id as u32));
            }
            GuardAction::Resume(ids) => {
                for id in ids {
                    processes::resume(&tree(id as u32));
                }
            }
            GuardAction::Warn => {}
            GuardAction::Kill(id) => {
                processes::kill_all(&tree(id as u32), &g.keep());
            }
        }
    }
    g.enable("wait", s.guard.is_warning());
    set_tooltip(app, status_tip(g.texts(), &s));
}

/// What the tray's tooltip says about the guardian's state, in the menu's language.
fn status_tip(t: &'static Texts, s: &State) -> &'static str {
    if s.panic.is_active() {
        if s.panic_frozen.is_empty() {
            t.killed
        } else {
            t.frozen
        }
    } else if s.guard.is_warning() {
        t.low_memory
    } else if !s.guard.frozen().is_empty() {
        t.guard_frozen
    } else {
        t.idle
    }
}

/// Follows the panel's language: a change in Settings relabels the tray menu and its tooltip in place within about
/// a second, with nothing restarted. Apart from the resource guard's tick, so a slow look at memory or at the core's
/// health never delays it.
fn watch_language(app: &AppHandle) {
    loop {
        if let Some(lang) = panel_lang() {
            let g = app.state::<Guardian>();
            if g.set_texts(texts(lang)) {
                let s = g.lock();
                set_tooltip(app, status_tip(g.texts(), &s));
            }
        }
        std::thread::sleep(LANGUAGE_TICK);
    }
}

/// The core's port, from the `core.json` it writes in the data folder.
fn core_port() -> Option<u16> {
    let text = std::fs::read_to_string(murmuria_platform::data_dir().join("core.json")).ok()?;
    let start = text.find("\"port\"")? + 6;
    let digits: String = text[start..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok().filter(|p| *p != 0)
}

/// The language the panel chose (the `ui.language` setting), when the core answers.
fn panel_lang() -> Option<Lang> {
    let (status, body) = core_call("GET", "/api/settings")?;
    if status != 200 {
        return None;
    }
    language_choice(&body).map(|c| Lang::from_choice(&c))
}

/// The `ui.language` value in the core's `GET /api/settings` answer (`es`, `en` or `system`).
fn language_choice(body: &str) -> Option<String> {
    let settings: serde_json::Value = serde_json::from_str(body).ok()?;
    let choice = settings
        .as_array()?
        .iter()
        .find(|s| s["key"] == "ui.language")?["value"]
        .as_str()?
        .to_owned();
    Some(choice)
}

/// A small request to the core on 127.0.0.1; the status code, when it answers.
fn core_request(method: &str, path: &str) -> Option<u16> {
    core_call(method, path).map(|(status, _)| status)
}

/// A small request to the core on 127.0.0.1; the status code and the body, when it answers.
fn core_call(method: &str, path: &str) -> Option<(u16, String)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], core_port()?));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = Vec::new();
    // `Connection: close`: the answer ends when the core closes; a timeout still leaves what arrived.
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let status = text.get(9..12)?.parse().ok()?;
    let body = text.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    Some((status, body.to_owned()))
}

/// The panel's address once the core answers, waiting a little for it to start.
fn panel_url() -> Option<String> {
    for _ in 0..40 {
        if core_request("GET", "/api/health") == Some(200) {
            return core_port().map(|p| format!("http://127.0.0.1:{p}/"));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    None
}

fn open_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    // Waiting for the core must not block the tray, so the window is built from another thread.
    let app = app.clone();
    std::thread::spawn(move || {
        let url = panel_url().and_then(|u| u.parse().ok()).map_or_else(
            || WebviewUrl::App("index.html".into()),
            WebviewUrl::External,
        );
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if handle.get_webview_window("main").is_none() {
                let _ = WebviewWindowBuilder::new(&handle, "main", url)
                    .title("Murmuria")
                    .inner_size(1280.0, 820.0)
                    .min_inner_size(420.0, 520.0)
                    .build();
            }
        });
    });
}

/// Start the core from the guardian's own folder, if it is there. It belongs to the guardian's process tree, runs
/// without a window of its own and writes what it says to `logs/core.log` in the data folder.
fn start_core() -> Option<Child> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let exe = dir.join(format!("murmuria-core{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null()).env(CAN_SWAP, "1");
    if let Some((out, err)) = core_log() {
        cmd.stdout(out).stderr(err);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console; the core's own children inherit that
    }
    cmd.spawn().ok()
}

/// The core's log, kept to about a megabyte: past that, the old one becomes `core.1.log`.
fn core_log() -> Option<(std::fs::File, std::fs::File)> {
    let logs = murmuria_platform::data_dir().join("logs");
    std::fs::create_dir_all(&logs).ok()?;
    let path = logs.join("core.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::rename(&path, logs.join("core.1.log"));
    }
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()?;
    let err = out.try_clone().ok()?;
    Some((out, err))
}

/// A core that is alive but no longer answers is as good as dead: after about a minute of silence it is stopped, and
/// the next look starts a new one, stopping first what the old one left running.
fn watch_health(app: &AppHandle) {
    let g = app.state::<Guardian>();
    {
        let core = g.core();
        if core.child.is_none() || core.started.elapsed() < Duration::from_secs(30) {
            return;
        }
    }
    let answers = core_request("GET", "/api/health") == Some(200);
    let mut core = g.core();
    if answers {
        core.misses = 0;
        // Half a minute alive and answering: a new version has proved itself.
        if let Some(update) = Update::here().filter(Update::trying) {
            update.proved();
        }
        return;
    }
    core.misses += 1;
    if core.misses >= HEALTH_MISSES {
        core.misses = 0;
        if let Some(child) = core.child.as_mut() {
            let _ = child.kill();
        }
    }
}

/// With no core running: put the version it left ready in place, or, when a new one did not stay up, the previous one.
fn swap_version(leaves: bool) {
    let Some(update) = Update::here() else {
        return;
    };
    let done = if leaves {
        let commit = update.ready().unwrap_or_default();
        // Not tried again until there is another version.
        update
            .apply()
            .inspect_err(|_| update.fail(&commit, Failure::Start))
    } else if update.trying() {
        let commit = std::fs::read_to_string(update.home().join(COMMIT)).unwrap_or_default();
        update
            .undo()
            .map(|()| update.fail(commit.trim(), Failure::Start))
    } else {
        return;
    };
    let said = match (done, leaves) {
        (Ok(()), true) => "guardian: a new version is in place".to_owned(),
        (Ok(()), false) => {
            "guardian: the new version did not stay up; the previous one is back".to_owned()
        }
        (Err(e), true) => format!("guardian: the new version could not be put in place: {e}"),
        (Err(e), false) => format!("guardian: the previous version could not be put back: {e}"),
    };
    if let Some((mut log, _)) = core_log() {
        let _ = writeln!(log, "{said}");
    }
}

/// If the core died (closed from outside, or crashed), start it again; the open window moves to its new address.
/// What the dead core left running is stopped first, so no task ever runs twice.
fn keep_core_alive(app: &AppHandle) {
    let g = app.state::<Guardian>();
    let now = Instant::now();
    {
        let mut core = g.core();
        let (status, old) = {
            let Some(child) = core.child.as_mut() else {
                return;
            };
            match child.try_wait() {
                Ok(None) => return,
                Ok(status) => (status, child.id()),
                Err(_) => (None, child.id()),
            }
        };
        // Another core already serves this data folder: try again later, in case it goes away.
        let other_core = status.and_then(|s| s.code())
            == Some(i32::from(murmuria_platform::CORE_ALREADY_RUNNING));
        if other_core {
            match core.retry_at {
                None => {
                    core.retry_at = Some(now + Duration::from_secs(30));
                    return;
                }
                Some(at) if now < at => return,
                Some(_) => {}
            }
        }
        core.retry_at = None;
        let ours = processes::contained();
        let orphans: Vec<u32> = processes::descendants(old)
            .into_iter()
            .filter(|p| ours.contains(p))
            .collect();
        processes::kill_all(&orphans, &[]);
        if !other_core {
            let leaves =
                status.and_then(|s| s.code()) == Some(i32::from(murmuria_platform::UPDATE_READY));
            swap_version(leaves);
        }
        core.child = start_core();
        if core.child.is_none() {
            // A program that cannot even be started has not stayed up either.
            swap_version(false);
            core.child = start_core();
        }
        core.started = now;
        core.misses = 0;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(url) = panel_url().and_then(|u| u.parse().ok()) else {
            return;
        };
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = handle.get_webview_window("main") {
                let _ = w.navigate(url);
            }
        });
    });
}

fn main() {
    // First of all, so nothing Murmuria starts can outlive the guardian.
    if let Err(e) = processes::contain_tree() {
        eprintln!("murmuria-guardian: process containment failed: {e}");
    }
    let t = texts(Lang::detect());
    let shortcut = Shortcut::new(
        Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT),
        Code::KeyM,
    );

    let app = tauri::Builder::default()
        // First: opening Murmuria again, from any copy, brings the open window instead of a second guardian.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_window(app);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, pressed, event| {
                    if *pressed == shortcut && event.state() == ShortcutState::Pressed {
                        press_panic(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            if let Err(e) = app.global_shortcut().register(shortcut) {
                eprintln!("murmuria-guardian: Ctrl+Alt+Shift+M is taken by another program: {e}");
            }
            // Resume and Wait only light up when panic or the resource guard has something for them.
            let menu = Menu::new(app)?;
            let mut items = Vec::new();
            for entry in MENU {
                match entry.and_then(|id| Some((id, t.label(id)?))) {
                    Some((id, label)) => {
                        let on = !matches!(id, "resume" | "wait");
                        let item = MenuItem::with_id(app, id, label, on, None::<&str>)?;
                        menu.append(&item)?;
                        items.push(item);
                    }
                    None => menu.append(&PredefinedMenuItem::separator(app)?)?,
                }
            }
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or("the guardian has no icon")?;
            TrayIconBuilder::with_id(TRAY)
                .icon(icon)
                .tooltip(t.idle)
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => open_window(app),
                    "panic" => press_panic(app),
                    "resume" => resume_after_panic(app),
                    "wait" => postpone(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            app.manage(Guardian {
                state: Mutex::new(State::default()),
                texts: Mutex::new(t),
                core: Mutex::new(CoreSlot {
                    child: start_core(),
                    retry_at: None,
                    started: Instant::now(),
                    misses: 0,
                }),
                items,
            });
            // Opening Murmuria shows the panel; closing the window keeps the guardian in the tray.
            open_window(app.handle());
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(TICK);
                    tick(&handle);
                }
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || watch_language(&handle));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the guardian could not start");

    // Closing the window keeps the guardian in the tray; only Quit ends it.
    app.run(|_app, event| {
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
        {
            api.prevent_exit();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_comes_from_the_core_settings() {
        let body = r#"[
            {"key":"ui.theme","value":"dark","source":"global","inherited":"system"},
            {"key":"ui.language","value":"en","source":"global","inherited":"system"}
        ]"#;
        assert_eq!(language_choice(body).as_deref(), Some("en"));
        assert_eq!(
            language_choice(r#"[{"key":"ui.theme","value":"dark"}]"#),
            None
        );
        assert_eq!(language_choice("not json"), None);
    }

    #[test]
    fn the_tooltip_follows_the_language() {
        let s = State::default();
        assert_eq!(status_tip(texts(Lang::Es), &s), texts(Lang::Es).idle);
        let mut panicked = State::default();
        panicked.panic.press(Instant::now());
        panicked.panic_frozen = vec![1];
        assert_eq!(
            status_tip(texts(Lang::Es), &panicked),
            texts(Lang::Es).frozen
        );
        assert_eq!(
            status_tip(texts(Lang::En), &panicked),
            texts(Lang::En).frozen
        );
        panicked.panic_frozen.clear();
        assert_eq!(
            status_tip(texts(Lang::En), &panicked),
            texts(Lang::En).killed
        );
    }
}
