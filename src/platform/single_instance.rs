//! One window for files the shell opens: a launch that names files hands them to the OpenRage
//! already running, over a loopback socket whose port and token are in the settings folder.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILE: &str = "running-instance";
const TAKEN: &[u8] = b"ok";

fn file() -> Option<PathBuf> {
    crate::state::prefs::config_root().map(|root| root.join(FILE))
}

/// Take the paths later launches hand over, each launch's as one call of `deliver`.
pub fn listen(deliver: impl Fn(Vec<PathBuf>) + Send + 'static) {
    if let Some(file) = file() {
        if let Err(e) = listen_at(&file, deliver) {
            tracing::warn!("later launches will open their own window: {e}");
        }
    }
}

/// Hand `paths` to the OpenRage already running; `false` when none took them.
pub fn hand_over(paths: &[PathBuf]) -> bool {
    file().is_some_and(|file| hand_over_at(&file, paths))
}

fn listen_at(file: &Path, deliver: impl Fn(Vec<PathBuf>) + Send + 'static) -> std::io::Result<()> {
    use std::hash::{BuildHasher, Hasher};
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    // The standard library's per-process random keys: enough that another account cannot guess it.
    let token = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let token = format!("{token:016x}");
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // ⚠ The newest window wins the file, so files open in the window started last.
    std::fs::write(
        file,
        format!(
            "{} {token} {}",
            listener.local_addr()?.port(),
            std::process::id()
        ),
    )?;
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if let Some(paths) = receive(stream, &token) {
                    deliver(paths);
                }
            }
        })?;
    Ok(())
}

fn receive(stream: TcpStream, token: &str) -> Option<Vec<PathBuf>> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut lines = BufReader::new(&stream).lines();
    if lines.next()?.ok()? != token {
        return None;
    }
    let paths: Vec<PathBuf> = lines
        .map_while(Result::ok)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect();
    (&stream).write_all(TAKEN).ok()?;
    (!paths.is_empty()).then_some(paths)
}

fn hand_over_at(file: &Path, paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    let mut parts = text.split_whitespace();
    let (Some(port), Some(token), Some(pid)) = (
        parts.next().and_then(|p| p.parse::<u16>().ok()),
        parts.next(),
        parts.next().and_then(|p| p.parse::<u32>().ok()),
    ) else {
        return false;
    };
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    // ponytail: a path that is not Unicode is sent lossily and will not open; send bytes if one turns up.
    let mut message = format!("{token}\n");
    for path in paths {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        message.push_str(&path.to_string_lossy());
        message.push('\n');
    }
    allow_foreground(pid);
    let mut answer = Vec::new();
    let sent = stream.write_all(message.as_bytes()).is_ok()
        && stream.shutdown(std::net::Shutdown::Write).is_ok()
        && stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .is_ok()
        && stream.read_to_end(&mut answer).is_ok();
    sent && answer == TAKEN
}

/// Let the running window come to the front: Windows refuses that to a process the user did not just start.
fn allow_foreground(pid: u32) {
    #[cfg(windows)]
    // SAFETY: takes a process id by value and reads no memory of ours.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
    #[cfg(not(windows))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_hands_its_files_to_the_first_and_to_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let named = vec![dir.path().join("a.ztd"), dir.path().join("b c.rpf")];
        assert!(!hand_over_at(&file, &named), "nothing is running yet");

        let (tx, rx) = std::sync::mpsc::channel();
        listen_at(&file, move |paths| tx.send(paths).unwrap()).unwrap();
        assert!(
            !hand_over_at(&file, &[]),
            "a launch naming nothing opens its own window"
        );
        assert!(hand_over_at(&file, &named));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), named);

        // A wrong token is refused, and so is a file left by a window that has closed.
        let text = std::fs::read_to_string(&file).unwrap();
        let port = text.split_whitespace().next().unwrap();
        std::fs::write(&file, format!("{port} 0000 1")).unwrap();
        assert!(!hand_over_at(&file, &named));
        std::fs::write(&file, "1 0000 1").unwrap();
        assert!(!hand_over_at(&file, &named));
        assert!(rx.try_recv().is_err());
    }
}
