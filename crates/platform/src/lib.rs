//! Everything that differs between Windows, macOS and Linux lives behind this crate (record 0001, E7): process
//! trees, memory and GPU readings, the tray, the global hotkey, start-up and paths. The rest of Murmuria never
//! checks the operating system itself.
//!
//! Each piece arrives with the step that needs it: so far the operating system, the memory reading and the
//! process tree.

pub mod processes;
pub mod update;

/// The core's exit code when another core already runs on the same data folder.
pub const CORE_ALREADY_RUNNING: u8 = 3;

/// The core's exit code when it leaves so the guardian puts a new version in place ([`update`]).
pub const UPDATE_READY: u8 = 4;

/// How work is started on Windows: without a console window and below the programs the owner uses, so the computer stays
/// quick. What it starts in turn gets the same priority.
#[cfg(windows)]
pub const WORK_FLAGS: u32 = 0x0800_0000 | 0x0000_4000; // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS

/// Total and available physical memory, in bytes. "Available" is what the system can give to new work without
/// swapping, which is what the resource guard compares with its reserve.
pub fn memory() -> (u64, u64) {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    (sys.total_memory(), sys.available_memory())
}

/// What is free on the disk `path` is on, in bytes; None when it cannot be told. `path` need not exist yet.
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    let there = path.ancestors().find_map(|p| p.canonicalize().ok())?;
    // Windows' long form, `\\\\?\\C:\\x`, never matches the disk's own `C:\\`.
    let plain = there.to_string_lossy().replace(r"\\?\", "");
    let disks = sysinfo::Disks::new_with_refreshed_list();
    disks
        .iter()
        .filter(|d| std::path::Path::new(&plain).starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(sysinfo::Disk::available_space)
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
    fn the_free_space_of_a_folder_still_to_be_made_is_its_disks() {
        let dir = std::env::temp_dir();
        let free = super::free_space(&dir).unwrap();
        assert!(free > 0);
        assert!(super::free_space(&dir.join("not-there").join("yet")).is_some());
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
