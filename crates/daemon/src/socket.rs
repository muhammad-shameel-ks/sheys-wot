//! Binding the daemon's endpoint safely: a Unix socket, or a named pipe on Windows.

use std::io;
use std::path::Path;

#[cfg(unix)]
pub use unix::{Listener, bind};
#[cfg(windows)]
pub use windows::{Listener, bind};

#[cfg(unix)]
mod unix {
    use super::*;
    use tokio::net::{UnixListener, UnixStream};

    #[derive(Debug)]
    pub struct Listener(UnixListener);

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<UnixStream> {
            self.0.accept().await.map(|(s, _)| s)
        }

        /// Unix sockets are protected by their file mode; no token needed.
        pub fn token(&self) -> Option<&str> {
            None
        }
    }

    /// Bind `path` (mode 0600, parent directory 0700 when newly created).
    ///
    /// A leftover socket from a crashed daemon is removed; a live one is an error so two
    /// daemons never share a database.
    pub async fn bind(path: &Path) -> io::Result<Listener> {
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
        Ok(Listener(listener))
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

    fn create_private_dir(dir: &Path) -> io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }

    fn set_private(path: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
}

/// Windows has no Unix sockets in std/tokio, so the daemon listens on a loopback TCP port it
/// picks and publishes `{"port", "token"}` in the endpoint file (under the user's profile, which
/// other users cannot read). Clients must present the token in their `Hello`.
#[cfg(windows)]
mod windows {
    use super::*;
    use tokio::net::{TcpListener, TcpStream};

    pub struct Listener {
        inner: TcpListener,
        token: String,
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<TcpStream> {
            let (s, _) = self.inner.accept().await?;
            let _ = s.set_nodelay(true);
            Ok(s)
        }

        /// What every client's `Hello` must carry.
        pub fn token(&self) -> Option<&str> {
            Some(&self.token)
        }
    }

    pub async fn bind(path: &Path) -> io::Result<Listener> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        if let Ok(raw) = std::fs::read(path) {
            let live = serde_json::from_slice::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| v.get("port").and_then(serde_json::Value::as_u64))
                .and_then(|p| u16::try_from(p).ok());
            if let Some(port) = live
                && TcpStream::connect(("127.0.0.1", port)).await.is_ok()
            {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("a daemon is already listening ({})", path.display()),
                ));
            }
            std::fs::remove_file(path)?;
        }
        let inner = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = inner.local_addr()?.port();
        let token = wot_core::vault::random_token()?;
        std::fs::write(
            path,
            serde_json::json!({ "port": port, "token": token }).to_string(),
        )?;
        Ok(Listener { inner, token })
    }
}

#[cfg(all(test, unix))]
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
