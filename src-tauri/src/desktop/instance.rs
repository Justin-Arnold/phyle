//! One Phyle per data folder. The Phyle that owns the store listens on a
//! socket in the data folder; another one started on the same folder asks it
//! to come forward and exits, so two never run the same jobs.
//!
//! The message is one line: `show`, then the activation token the desktop
//! gave the new process, if any, which lets a Wayland compositor bring the
//! window to the front.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// How long a new Phyle keeps trying the socket, for an owner still starting.
const TRYING_FOR: Duration = Duration::from_secs(3);

/// The longest message read, so a stray client can't fill memory.
const MESSAGE_MAX: u64 = 4096;

/// The environment variables a desktop puts its activation token in:
/// Wayland's, then X11's.
const TOKEN_VARIABLES: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

/// Listens on `socket` on a thread of its own, calling `on_show` with the
/// activation token each time another Phyle asks to come forward. A socket
/// left by a Phyle that ended is replaced.
pub fn listen(socket: &Path, on_show: impl Fn(Option<String>) + Send + 'static) -> io::Result<()> {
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
                if let Some(token) = read_show(stream) {
                    on_show(token);
                }
            }
        })?;
    Ok(())
}

/// The token from a `show` message, `Some(None)` when it came without one,
/// and `None` for anything else.
fn read_show(stream: UnixStream) -> Option<Option<String>> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut line = String::new();
    BufReader::new(stream.take(MESSAGE_MAX))
        .read_line(&mut line)
        .ok()?;
    let mut words = line.trim_end().splitn(2, ' ');
    if words.next()? != "show" {
        return None;
    }
    Some(
        words
            .next()
            .map(str::to_string)
            .filter(|token| !token.is_empty()),
    )
}

/// Asks the Phyle listening on `socket` to come forward, passing on this
/// process's activation token. Keeps trying for a few seconds, in case it's
/// still starting.
pub fn hand_off(socket: &Path) -> io::Result<()> {
    let token = TOKEN_VARIABLES
        .iter()
        .find_map(|variable| std::env::var(variable).ok())
        .filter(|token| !token.is_empty() && !token.contains(char::is_whitespace));
    send_show(socket, token.as_deref())
}

fn send_show(socket: &Path, token: Option<&str>) -> io::Result<()> {
    let started = Instant::now();
    let mut stream = loop {
        match UnixStream::connect(socket) {
            Ok(stream) => break stream,
            Err(error) if started.elapsed() >= TRYING_FOR => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    };
    let message = match token {
        Some(token) => format!("show {token}\n"),
        None => "show\n".to_string(),
    };
    stream.write_all(message.as_bytes())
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
        listen(&socket, move |token| {
            let _ = shown.send(token);
        })
        .expect("listen");

        send_show(&socket, Some("token-1")).expect("ask with a token");
        send_show(&socket, None).expect("ask without one");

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

        listen(&socket, move |token| {
            let _ = shown.send(token);
        })
        .expect("listen over the stale socket");
        send_show(&socket, None).expect("ask");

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
        listen(&socket, move |token| {
            let _ = shown.send(token);
        })
        .expect("listen");

        UnixStream::connect(&socket)
            .and_then(|mut stream| stream.write_all(b"quit\n"))
            .expect("send something else");
        send_show(&socket, Some("after")).expect("ask");

        assert_eq!(
            asks.recv_timeout(Duration::from_secs(5))
                .expect("only the show"),
            Some("after".into())
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn asking_with_nobody_listening_gives_up() {
        let folder = scratch("nobody");
        let started = Instant::now();

        assert!(send_show(&folder.join("phyle.sock"), None).is_err());
        assert!(started.elapsed() >= TRYING_FOR);
        let _ = fs::remove_dir_all(folder);
    }
}
