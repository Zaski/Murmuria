//! One core per data folder. The core holds an exclusive lock on `core.lock` for as long as it runs, so a second
//! core on the same data never starts. The system frees the lock when the process ends, even after a crash.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::Path;

pub use murmuria_platform::CORE_ALREADY_RUNNING;

/// The lock, held while the returned file lives; `None` when another process holds it.
pub fn hold(data: &Path) -> std::io::Result<Option<File>> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("core.lock"))?;
    match file.try_lock() {
        Ok(()) => {
            let _ = file.set_len(0);
            let _ = write!(file, "{}", std::process::id());
            Ok(Some(file))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_core_cannot_take_the_data_folder() {
        let dir = std::env::temp_dir().join(format!("murmuria-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let first = hold(&dir).expect("lock").expect("the first core takes it");
        assert!(
            hold(&dir).expect("lock").is_none(),
            "a second core must not start"
        );
        drop(first);
        assert!(
            hold(&dir).expect("lock").is_some(),
            "free again once the first core is gone"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
