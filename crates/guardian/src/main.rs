//! Murmuria's guardian (records 0001 and 0003): a Tauri 2 app that owns the tray icon, so Murmuria never runs
//! unseen, the panic button (app, tray and Ctrl+Alt+Shift+M), the resource guard and the tree of every process
//! Murmuria starts. When the guardian dies, all of them die. Built in rewrite step 3.

fn main() {
    println!(
        "murmuria-guardian {} on {:?}: skeleton only",
        env!("CARGO_PKG_VERSION"),
        murmuria_platform::current()
    );
}
