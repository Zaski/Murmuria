//! Murmuria's guardian (records 0001 and 0003): a Tauri 2 app that owns the tray icon, so Murmuria never runs
//! unseen, the panic button (tray and Ctrl+Alt+Shift+M), the resource guard, the tree of every process Murmuria
//! starts and the window that shows the panel the core serves. When the guardian exits or crashes, all of them die.
//!
//! The icons are the current Murmuria icon until the iconography is decided.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod texts;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use murmuria_platform::processes;
use murmuria_supervisor::panic::{Panic, PanicAction};
use murmuria_supervisor::resources::{GuardAction, ResourceGuard, Work};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use texts::{Lang, Texts, texts};

/// How often the resource guard looks at memory.
const TICK: Duration = Duration::from_secs(5);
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

struct Guardian {
    state: Mutex<State>,
    texts: &'static Texts,
    /// The core, started as a child; panic and the guard act on its work, never on it.
    core: Option<u32>,
    resume_item: MenuItem<Wry>,
    wait_item: MenuItem<Wry>,
}

impl Guardian {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The core and the guardian's own window (its web view's processes): panic and the guard never touch them.
    fn keep(&self) -> Vec<u32> {
        let under_core = self.core.map(processes::descendants).unwrap_or_default();
        let mut keep: Vec<u32> = self.core.into_iter().collect();
        keep.extend(
            processes::descendants(std::process::id())
                .into_iter()
                .filter(|p| Some(*p) != self.core && !under_core.contains(p)),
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
            let _ = g.resume_item.set_enabled(true);
            set_tooltip(app, g.texts.frozen);
        }
        PanicAction::KillAll => {
            // The core stops taking tasks first, so nothing starts again behind the kill.
            let _ = core_request("POST", "/api/panic");
            processes::kill_all(&work, &g.keep());
            s.panic_frozen.clear();
            let mode = s.guard.mode;
            s.guard = ResourceGuard::default(); // what was frozen is gone
            s.guard.mode = mode;
            let _ = g.resume_item.set_enabled(false);
            set_tooltip(app, g.texts.killed);
        }
    }
}

fn resume_after_panic(app: &AppHandle) {
    let g = app.state::<Guardian>();
    let mut s = g.lock();
    processes::resume(&s.panic_frozen);
    s.panic_frozen.clear();
    s.panic.resume();
    let _ = g.resume_item.set_enabled(false);
    set_tooltip(app, g.texts.idle);
}

fn postpone(app: &AppHandle) {
    let g = app.state::<Guardian>();
    g.lock().guard.postpone(Instant::now());
}

/// One look at memory. The pieces of work are the core's children, each with its own tree.
fn tick(app: &AppHandle) {
    let g = app.state::<Guardian>();
    let mut s = g.lock();
    if s.panic.is_active() {
        return; // panic owns everything until the user resumes
    }
    let now = Instant::now();
    let roots = g.core.map(processes::children).unwrap_or_default();
    s.seen.retain(|p, _| roots.contains(p));
    let work: Vec<Work> = roots
        .iter()
        .map(|p| Work {
            id: u64::from(*p),
            started: *s.seen.entry(*p).or_insert(now),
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
    let warning = s.guard.is_warning();
    let _ = g.wait_item.set_enabled(warning);
    let tip = if warning {
        g.texts.low_memory
    } else if !s.guard.frozen().is_empty() {
        g.texts.guard_frozen
    } else {
        g.texts.idle
    };
    set_tooltip(app, tip);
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

/// A small request to the core on 127.0.0.1; the status code, when it answers.
fn core_request(method: &str, path: &str) -> Option<u16> {
    let addr = SocketAddr::from(([127, 0, 0, 1], core_port()?));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut head = [0u8; 12];
    stream.read_exact(&mut head).ok()?;
    std::str::from_utf8(&head[9..12]).ok()?.parse().ok()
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

/// Start the core from the guardian's own folder, if it is there. It belongs to the guardian's process tree.
fn start_core() -> Option<u32> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let exe = dir.join(format!("murmuria-core{}", std::env::consts::EXE_SUFFIX));
    std::process::Command::new(exe).spawn().ok().map(|c| c.id())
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
            let open = MenuItem::with_id(app, "open", t.open, true, None::<&str>)?;
            let panic = MenuItem::with_id(app, "panic", t.panic, true, None::<&str>)?;
            let resume_item = MenuItem::with_id(app, "resume", t.resume, false, None::<&str>)?;
            let wait_item = MenuItem::with_id(app, "wait", t.wait, false, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", t.quit, true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[
                    &open,
                    &PredefinedMenuItem::separator(app)?,
                    &panic,
                    &resume_item,
                    &wait_item,
                    &PredefinedMenuItem::separator(app)?,
                    &quit,
                ],
            )?;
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
                texts: t,
                core: start_core(),
                resume_item,
                wait_item,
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
