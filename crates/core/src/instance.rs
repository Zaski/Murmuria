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

/// Where the core listens. A port named by the caller is used or the start fails. Otherwise the core takes the
/// port it had last time, kept in `core.port`, so the interface keeps its address, and with it what the browser
/// keeps for that address (language, theme, drafts). When that port is taken the system picks a free one.
pub async fn listen(data: &Path, fixed: Option<u16>) -> std::io::Result<tokio::net::TcpListener> {
    if let Some(port) = fixed {
        return tokio::net::TcpListener::bind(("127.0.0.1", port)).await;
    }
    let saved = data.join("core.port");
    let last: u16 = std::fs::read_to_string(&saved)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", last)).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?,
    };
    if let Ok(addr) = listener.local_addr() {
        let _ = std::fs::write(&saved, addr.port().to_string());
    }
    Ok(listener)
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

    #[tokio::test]
    async fn the_core_keeps_its_port_between_starts_and_moves_when_it_is_taken() {
        let dir = std::env::temp_dir().join(format!(
            "mu-core-port-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let first = listen(&dir, None).await.unwrap();
        let port = first.local_addr().unwrap().port();
        drop(first);
        let again = listen(&dir, None).await.unwrap();
        assert_eq!(again.local_addr().unwrap().port(), port);
        // Still taken by `again`: the next start gets another port and remembers it.
        let moved = listen(&dir, None).await.unwrap();
        let other = moved.local_addr().unwrap().port();
        assert_ne!(other, port);
        assert_eq!(
            std::fs::read_to_string(dir.join("core.port")).unwrap(),
            other.to_string()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
