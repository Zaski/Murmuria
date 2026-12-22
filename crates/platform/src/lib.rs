//! Everything that differs between Windows, macOS and Linux lives behind this crate (record 0001, E7): process
//! trees, memory and GPU readings, the tray, the global hotkey, start-up and paths. The rest of Murmuria never
//! checks the operating system itself.
//!
//! Each piece arrives with the step that needs it: so far the operating system, the memory reading and the
//! process tree.

pub mod processes;

/// The core's exit code when another core already runs on the same data folder.
pub const CORE_ALREADY_RUNNING: u8 = 3;

/// Total and available physical memory, in bytes. "Available" is what the system can give to new work without
/// swapping, which is what the resource guard compares with its reserve.
pub fn memory() -> (u64, u64) {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    (sys.total_memory(), sys.available_memory())
}

/// The operating systems Murmuria supports from the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

/// The operating system this build runs on.
pub const fn current() -> Os {
    if cfg!(target_os = "windows") {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Linux
    }
}

/// Where Murmuria keeps each user's data (database, config, artifacts), unless MURMURIA_DATA says otherwise:
/// `%APPDATA%\Murmuria` on Windows, `~/Library/Application Support/Murmuria` on macOS and
/// `$XDG_DATA_HOME/murmuria` (or `~/.local/share/murmuria`) on Linux. Never inside a repository.
pub fn data_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    if let Some(dir) = std::env::var_os("MURMURIA_DATA").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = || {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    match current() {
        Os::Windows => std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(home)
            .join("Murmuria"),
        Os::MacOs => home().join("Library/Application Support/Murmuria"),
        Os::Linux => std::env::var_os("XDG_DATA_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".local/share"))
            .join("murmuria"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn memory_reading_is_plausible() {
        let (total, available) = super::memory();
        assert!(total > 0 && available <= total);
    }

    #[test]
    fn current_matches_the_build_target() {
        let expected = match std::env::consts::OS {
            "windows" => super::Os::Windows,
            "macos" => super::Os::MacOs,
            _ => super::Os::Linux,
        };
        assert_eq!(super::current(), expected);
    }
}
