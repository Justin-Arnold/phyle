//! Mounts a GVFS location with `gio mount`, answering its login prompts
//! through a pipe.
//!
//! GVFS drops a password written into a URI, so the password has to answer
//! gio's `Password:` prompt instead. That also keeps it out of the command
//! line, where any local process could read it.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How long a mount may take before Phyle stops waiting for the server.
pub(crate) const MOUNT_LIMIT: Duration = Duration::from_secs(45);

/// How long a new mount's folder may fail to read while GVFS catches up.
pub(crate) const SETTLE_LIMIT: Duration = Duration::from_secs(4);

/// gio reads each answer into a 256-byte buffer that also holds the newline
/// and the terminating zero.
const LONGEST_ANSWER: usize = 254;

/// System reasons that mean the server could not be reached at all.
const UNREACHABLE: [&str; 7] = [
    "no route to host",
    "timed out",
    "connection refused",
    "host is down",
    "network is unreachable",
    "name or service not known",
    "could not resolve",
];

/// The login Phyle gives when gio asks for one.
#[derive(Debug, Default, Clone)]
pub(crate) struct Login {
    pub user: Option<String>,
    pub domain: Option<String>,
    pub password: Option<String>,
}

impl Login {
    fn sendable(&self) -> bool {
        [&self.user, &self.domain, &self.password]
            .into_iter()
            .flatten()
            .all(|answer| answer.len() <= LONGEST_ANSWER && !answer.contains(['\n', '\r']))
    }
}

/// Why a mount did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MountFailure {
    /// gio asked for the password a second time. GVFS asks again both when
    /// the login is wrong and when the account may not open the location.
    LoginRefused,
    /// The server asked for a password and the connection has none.
    PasswordNeeded,
    /// A login value is longer than gio can read, or has a line break.
    LoginUnsendable,
    /// gio asked a question Phyle does not answer, such as whether to trust
    /// an unknown host key. Holds the question.
    Question(String),
    /// The server could not be reached. Holds the system's reason.
    Unreachable(String),
    /// The location does not exist on the server.
    NotFound,
    /// gio did not finish in time.
    TimedOut,
    /// gio could not be started. Holds the reason.
    NotStarted(String),
    /// Any other error gio reported. Holds its message.
    Failed(String),
}

impl MountFailure {
    /// Reads the error line gio prints, such as
    /// `gio: smb://nas/media/: Failed to mount Windows share: No route to host`.
    pub(crate) fn from_gio_error(text: &str) -> Self {
        let line = text
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .unwrap_or_default();
        let message = line
            .strip_prefix("gio: ")
            .and_then(|rest| rest.split_once(": "))
            .map_or(line, |(_, message)| message);
        let reason = message.rsplit(": ").next().unwrap_or(message);
        let lowered = reason.to_lowercase();

        if UNREACHABLE.iter().any(|known| lowered.contains(known)) {
            Self::Unreachable(reason.to_string())
        } else if lowered.contains("no such file or directory") {
            Self::NotFound
        } else if lowered.contains("permission denied") {
            Self::LoginRefused
        } else if message.is_empty() {
            Self::Failed("gio gave no reason".to_string())
        } else {
            Self::Failed(message.to_string())
        }
    }
}

/// Mounts `uri`, answering gio's prompts from `login`.
pub(crate) fn mount(uri: &str, login: &Login) -> Result<(), MountFailure> {
    mount_with(OsStr::new("gio"), uri, login, MOUNT_LIMIT)
}

fn mount_with(
    program: &OsStr,
    uri: &str,
    login: &Login,
    limit: Duration,
) -> Result<(), MountFailure> {
    if !login.sendable() {
        return Err(MountFailure::LoginUnsendable);
    }

    let mut child = Command::new(program)
        .arg("mount")
        .arg(uri)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| MountFailure::NotStarted(error.to_string()))?;

    let prompts = child.stdout.take();
    let answers = child.stdin.take();
    let errors = child.stderr.take();
    let login = login.clone();
    let talk = thread::spawn(move || {
        let mut conversation = Conversation::new(login, answers);
        prompts.and_then(|prompts| conversation.follow(prompts))
        // The conversation drops here, closing gio's input.
    });
    let complaint = thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut errors) = errors {
            let _ = errors.read_to_string(&mut text);
        }
        text
    });

    let finished = wait_until(&mut child, Instant::now() + limit);
    let stopped = talk.join().ok().flatten();
    let complaint = complaint.join().unwrap_or_default();

    match finished {
        Finish::Succeeded => Ok(()),
        Finish::Killed => Err(MountFailure::TimedOut),
        Finish::Failed => Err(stopped.unwrap_or_else(|| MountFailure::from_gio_error(&complaint))),
    }
}

/// Waits until a new mount's folder can be read.
///
/// When a location is mounted again soon after it was unmounted, its folder
/// shows up in GVFS's FUSE folder at once, but reading it fails with an
/// input/output error until about a second and a half after the unmount.
/// This waits while that lasts, up to [`SETTLE_LIMIT`]. Any other outcome
/// returns at once, so a real error still reaches the caller's next read.
pub(crate) fn settle(folder: &Path) {
    settle_with(
        || fs::metadata(folder).map(drop),
        SETTLE_LIMIT,
        Duration::from_millis(100),
    );
}

/// Reads until `read` gives something other than an input/output error, or
/// until `limit` has passed. True when the last read worked.
fn settle_with(mut read: impl FnMut() -> io::Result<()>, limit: Duration, pause: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        match read() {
            Err(error) if error.raw_os_error() == Some(libc::EIO) && Instant::now() < deadline => {
                thread::sleep(pause);
            }
            outcome => return outcome.is_ok(),
        }
    }
}

enum Finish {
    Succeeded,
    Failed,
    Killed,
}

/// Waits for gio to exit, killing it at the deadline.
fn wait_until(child: &mut Child, deadline: Instant) -> Finish {
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Finish::Succeeded,
            Ok(Some(_)) => return Finish::Failed,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            outcome => {
                let _ = child.kill();
                let _ = child.wait();
                return match outcome {
                    Ok(None) => Finish::Killed,
                    _ => Finish::Failed,
                };
            }
        }
    }
}

/// A prompt gio has printed and is waiting on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prompt {
    User,
    Domain,
    Password,
    Choice,
}

impl Prompt {
    /// Reads a prompt such as `Password: ` or `Domain [WORKGROUP]: ` at the
    /// end of gio's output.
    fn waiting_in(text: &str) -> Option<Self> {
        let text = text.strip_suffix(": ")?;
        let label = match text.split_once(" [") {
            Some((label, default)) if default.ends_with(']') => label,
            Some(_) => return None,
            None => text,
        };

        match label {
            "User" => Some(Self::User),
            "Domain" => Some(Self::Domain),
            "Password" => Some(Self::Password),
            "Choice" => Some(Self::Choice),
            _ => None,
        }
    }
}

/// Follows gio's output and answers each prompt in turn.
struct Conversation<W: Write> {
    login: Login,
    answers: Option<W>,
    passwords_given: usize,
    /// Whole lines gio printed since the last answer.
    heard: Vec<String>,
    /// Output after the last whole line.
    unread: Vec<u8>,
}

impl<W: Write> Conversation<W> {
    fn new(login: Login, answers: Option<W>) -> Self {
        Self {
            login,
            answers,
            passwords_given: 0,
            heard: Vec::new(),
            unread: Vec::new(),
        }
    }

    /// Reads gio's output until it ends, or until a prompt can't be
    /// answered. Dropping the conversation then closes the answers pipe,
    /// which makes gio give up on the prompt it is waiting on.
    fn follow(&mut self, mut prompts: impl Read) -> Option<MountFailure> {
        let mut block = [0_u8; 1024];

        loop {
            let read = match prompts.read(&mut block) {
                Ok(0) | Err(_) => return None,
                Ok(read) => read,
            };
            self.unread.extend_from_slice(&block[..read]);
            self.take_lines();

            let Some(prompt) = Prompt::waiting_in(&String::from_utf8_lossy(&self.unread)) else {
                continue;
            };
            self.unread.clear();

            if let Err(failure) = self.answer(prompt) {
                return Some(failure);
            }
        }
    }

    fn take_lines(&mut self) {
        while let Some(end) = self.unread.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.unread.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if !line.is_empty() {
                self.heard.push(line);
            }
        }
    }

    fn answer(&mut self, prompt: Prompt) -> Result<(), MountFailure> {
        let reply = match prompt {
            Prompt::User => self.login.user.clone().unwrap_or_default(),
            Prompt::Domain => self.login.domain.clone().unwrap_or_default(),
            Prompt::Password if self.passwords_given > 0 => {
                return Err(MountFailure::LoginRefused);
            }
            Prompt::Password => {
                self.passwords_given += 1;
                self.login
                    .password
                    .clone()
                    .ok_or(MountFailure::PasswordNeeded)?
            }
            Prompt::Choice => return Err(MountFailure::Question(self.question())),
        };

        self.heard.clear();
        if let Some(answers) = self.answers.as_mut() {
            let _ = writeln!(answers, "{reply}").and_then(|()| answers.flush());
        }
        Ok(())
    }

    /// The question gio asked, without its numbered choices.
    fn question(&self) -> String {
        self.heard
            .iter()
            .filter(|line| !line.starts_with('['))
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    }
}
