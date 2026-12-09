//! Binding the daemon's Unix socket safely.

use std::io;
use std::path::Path;

use tokio::net::{UnixListener, UnixStream};

/// Bind `path` (mode 0600, parent directory 0700 when newly created).
///
/// A leftover socket from a crashed daemon is removed; a live one is an error so two
/// daemons never share a database.
pub async fn bind(path: &Path) -> io::Result<UnixListener> {
    check_len(path)?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        create_private_dir(dir)?;
    }
    if path.exists() {
        match UnixStream::connect(path).await {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("a daemon is already listening on {}", path.display()),
                ));
            }
            Err(_) => std::fs::remove_file(path)?,
        }
    }
    let listener = UnixListener::bind(path)?;
    set_private(path)?;
    Ok(listener)
}

/// `sockaddr_un` holds ~104 bytes on macOS and 108 on Linux; stay safely under both.
const MAX_SOCKET_PATH: usize = 100;

fn check_len(path: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let n = path.as_os_str().as_bytes().len();
    if n > MAX_SOCKET_PATH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "socket path is {n} bytes, over the ~{MAX_SOCKET_PATH} byte Unix limit: {}\n\
                 set WOT_SOCKET (or --socket) to a shorter path",
                path.display()
            ),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(unix)]
fn set_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn binds_private_and_replaces_stale_but_not_live_sockets() {
        use std::os::unix::fs::PermissionsExt;
        let tail: String = wot_protocol::TurnId::new()
            .0
            .chars()
            .rev()
            .take(8)
            .collect();
        let dir = std::env::temp_dir().join(format!("wd-{tail}"));
        let path = dir.join("run").join("s.sock");

        let first = bind(&path).await.unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        // Live: refuse.
        let err = bind(&path).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);

        // Stale (listener gone, file left behind): replace.
        drop(first);
        assert!(path.exists());
        bind(&path).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn explains_when_the_path_is_too_long() {
        let long = std::env::temp_dir().join("x".repeat(120)).join("s.sock");
        let err = bind(&long).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("WOT_SOCKET"), "{err}");
    }
}
