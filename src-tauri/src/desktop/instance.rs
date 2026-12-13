//! One Phyle per data folder. The Phyle that owns the store listens on a
//! socket in the data folder; another one started on the same folder asks it
//! to come forward and exits, so two never run the same jobs.
//!
//! The message is a line, `show`, then the activation token the desktop gave
//! the new process, if any, which lets a Wayland compositor bring the window
//! to the front. After it come the paths the new process was given, each
//! ended by a NUL byte, for the window to show.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How long a new Phyle keeps trying the socket, for an owner still starting.
const TRYING_FOR: Duration = Duration::from_secs(3);

/// The longest message read, so a stray client can't fill memory.
const MESSAGE_MAX: u64 = 256 * 1024;

/// The environment variables a desktop puts its activation token in:
/// Wayland's, then X11's.
const TOKEN_VARIABLES: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

/// Listens on `socket` on a thread of its own, calling `on_show` with the
/// activation token and the paths to show each time another Phyle asks to
/// come forward. A socket left by a Phyle that ended is replaced.
pub fn listen(
    socket: &Path,
    on_show: impl Fn(Option<String>, Vec<PathBuf>) + Send + 'static,
) -> io::Result<()> {
    match fs::remove_file(socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;

    thread::Builder::new()
        .name("phyle-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if let Some((token, paths)) = read_show(stream) {
                    on_show(token, paths);
                }
            }
        })?;
    Ok(())
}

/// The token and paths from a `show` message, and `None` for anything else.
/// A path that isn't absolute is left out.
fn read_show(stream: UnixStream) -> Option<(Option<String>, Vec<PathBuf>)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut reader = BufReader::new(stream.take(MESSAGE_MAX));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.trim_end().splitn(2, ' ');
    if words.next()? != "show" {
        return None;
    }
    let token = words
        .next()
        .map(str::to_string)
        .filter(|token| !token.is_empty());
    let mut rest = Vec::new();
    let _ = reader.read_to_end(&mut rest);
    let paths = rest
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(OsStr::from_bytes(path)))
        .filter(|path| path.is_absolute())
        .collect();
    Some((token, paths))
}

/// Asks the Phyle listening on `socket` to come forward and show `paths`,
/// passing on this process's activation token. Keeps trying for a few
/// seconds, in case it's still starting.
pub fn hand_off(socket: &Path, paths: &[PathBuf]) -> io::Result<()> {
    let token = TOKEN_VARIABLES
        .iter()
        .find_map(|variable| std::env::var(variable).ok())
        .filter(|token| !token.is_empty() && !token.contains(char::is_whitespace));
    send_show(socket, token.as_deref(), paths)
}

fn send_show(socket: &Path, token: Option<&str>, paths: &[PathBuf]) -> io::Result<()> {
    let started = Instant::now();
    let mut stream = loop {
        match UnixStream::connect(socket) {
            Ok(stream) => break stream,
            Err(error) if started.elapsed() >= TRYING_FOR => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    };
    let mut message = match token {
        Some(token) => format!("show {token}\n"),
        None => "show\n".to_string(),
    }
    .into_bytes();
    for path in paths {
        message.extend_from_slice(path.as_os_str().as_bytes());
        message.push(0);
    }
    stream.write_all(&message)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("phyle-instance-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("make a scratch folder");
        folder
    }

    #[test]
    fn another_phyle_asking_reaches_the_owner_with_its_token() {
        let folder = scratch("token");
        let socket = folder.join("phyle.sock");
        let (shown, asks) = mpsc::channel();
        listen(&socket, move |token, _| {
            let _ = shown.send(token);
        })
        .expect("listen");

        send_show(&socket, Some("token-1"), &[]).expect("ask with a token");
        send_show(&socket, None, &[]).expect("ask without one");

        let wait = Duration::from_secs(5);
        assert_eq!(
            asks.recv_timeout(wait).expect("first ask"),
            Some("token-1".into())
        );
        assert_eq!(asks.recv_timeout(wait).expect("second ask"), None);
        assert_eq!(
            fs::metadata(&socket).expect("socket").permissions().mode() & 0o777,
            0o600
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_socket_left_by_an_owner_that_ended_is_replaced() {
        let folder = scratch("stale");
        let socket = folder.join("phyle.sock");
        drop(UnixListener::bind(&socket).expect("bind a socket nobody serves"));
        let (shown, asks) = mpsc::channel();

        listen(&socket, move |token, _| {
            let _ = shown.send(token);
        })
        .expect("listen over the stale socket");
        send_show(&socket, None, &[]).expect("ask");

        assert_eq!(
            asks.recv_timeout(Duration::from_secs(5)).expect("ask"),
            None
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn anything_but_show_is_ignored() {
        let folder = scratch("ignored");
        let socket = folder.join("phyle.sock");
        let (shown, asks) = mpsc::channel();
        listen(&socket, move |token, _| {
            let _ = shown.send(token);
        })
        .expect("listen");

        UnixStream::connect(&socket)
            .and_then(|mut stream| stream.write_all(b"quit\n"))
            .expect("send something else");
        send_show(&socket, Some("after"), &[]).expect("ask");

        assert_eq!(
            asks.recv_timeout(Duration::from_secs(5))
                .expect("only the show"),
            Some("after".into())
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn the_paths_to_show_come_with_the_ask() {
        let folder = scratch("paths");
        let socket = folder.join("phyle.sock");
        let (shown, asks) = mpsc::channel();
        listen(&socket, move |token, paths| {
            let _ = shown.send((token, paths));
        })
        .expect("listen");

        let odd = PathBuf::from(OsStr::from_bytes(b"/srv/a\nb \xff"));
        let paths = [
            PathBuf::from("/srv/media"),
            PathBuf::from("relative"),
            odd.clone(),
        ];
        send_show(&socket, Some("token-2"), &paths).expect("ask with paths");
        // What a Phyle from before paths sends.
        UnixStream::connect(&socket)
            .and_then(|mut stream| stream.write_all(b"show\n"))
            .expect("ask the old way");

        let wait = Duration::from_secs(5);
        assert_eq!(
            asks.recv_timeout(wait).expect("the ask with paths"),
            (
                Some("token-2".into()),
                vec![PathBuf::from("/srv/media"), odd]
            )
        );
        assert_eq!(
            asks.recv_timeout(wait).expect("the old ask"),
            (None, vec![])
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn asking_with_nobody_listening_gives_up() {
        let folder = scratch("nobody");
        let started = Instant::now();

        assert!(send_show(&folder.join("phyle.sock"), None, &[]).is_err());
        assert!(started.elapsed() >= TRYING_FOR);
        let _ = fs::remove_dir_all(folder);
    }
}
