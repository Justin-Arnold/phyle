//! Running one program as root through `sudo -S`: the call to make, what the
//! run printed, and the error a failed run becomes.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::script::{CANCELLED, WATCHED_RUN};
use super::Sudo;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;

/// Phrases in sudo's stderr that say why it refused, checked in this order.
/// Nothing matching means the program itself failed. A rejected password
/// counts only on sudo's own lines, since programs say "try again" too.
const REFUSALS: &[(ErrorKind, &[&str])] = &[
    (
        ErrorKind::SudoForbidden,
        &["not in the sudoers", "may not run sudo"],
    ),
    (ErrorKind::SudoUnavailable, &["no new privileges"]),
    (
        ErrorKind::SudoRejected,
        &[
            "incorrect password",
            "try again",
            "authentication failure",
            "a password is required",
            "no password was provided",
            "conversation failed",
        ],
    ),
];

/// The kind of error stderr from a failed run points to: sudo refusing
/// (forbidden, unavailable, rejected), else [`ErrorKind::SudoFailed`].
pub(super) fn refusal(stderr: &str) -> ErrorKind {
    let lower = stderr.to_lowercase();
    let own = lower
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("sudo:") || *line == "sorry, try again.")
        .collect::<Vec<_>>();
    let says = |kind: ErrorKind, phrase: &str| {
        if kind == ErrorKind::SudoRejected {
            own.iter().any(|line| line.contains(phrase))
        } else {
            lower.contains(phrase)
        }
    };

    REFUSALS
        .iter()
        .find(|(kind, phrases)| phrases.iter().any(|phrase| says(*kind, phrase)))
        .map_or(ErrorKind::SudoFailed, |(kind, _)| *kind)
}

/// One program to run as root, its arguments, the folder to run it in, and
/// the path its errors name.
pub(super) struct Call<'a> {
    program: &'static str,
    /// The program named in errors: the one a script runs, else `program`.
    shown: &'static str,
    args: Vec<OsString>,
    about: Option<&'a Path>,
    within: Option<&'a Path>,
}

impl<'a> Call<'a> {
    pub(super) fn new(program: &'static str) -> Self {
        Self {
            program,
            shown: program,
            args: Vec::new(),
            about: None,
            within: None,
        }
    }

    /// `program` run through [`WATCHED_RUN`], so a cancel can stop it. Its
    /// arguments follow.
    pub(super) fn watched(program: &'static str) -> Self {
        Self::new("sh")
            .args(["-c", WATCHED_RUN, "phyle-run", program])
            .shown(program)
    }

    /// Names `program` in this call's errors.
    pub(super) fn shown(mut self, program: &'static str) -> Self {
        self.shown = program;
        self
    }

    pub(super) fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_os_string());
        self
    }

    pub(super) fn args<I>(mut self, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_os_string()));
        self
    }

    /// Names `path` in this call's errors.
    pub(super) fn about(mut self, path: &'a Path) -> Self {
        self.about = Some(path);
        self
    }

    /// Runs the program in `folder`.
    pub(super) fn within(mut self, folder: &'a Path) -> Self {
        self.within = Some(folder);
        self
    }

    /// The path this call's errors name.
    pub(super) fn about_path(&self) -> Option<&Path> {
        self.about
    }

    pub(super) fn path(&self) -> Option<String> {
        self.about.map(|path| path.to_string_lossy().into_owned())
    }

    /// The error a failed run of this call becomes: a sudo refusal in sudo's
    /// own words, else the program's stderr.
    pub(super) fn failure(&self, output: &Output) -> Error {
        let stderr = output.stderr();
        let kind = refusal(&stderr);
        let message = match kind {
            ErrorKind::SudoRejected => "The sudo password was not accepted.".to_string(),
            ErrorKind::SudoForbidden => "The current user is not allowed to run sudo.".to_string(),
            _ => match stderr.trim() {
                "" => format!("{} failed while running with sudo.", self.shown),
                detail => format!("{} failed while running with sudo: {detail}", self.shown),
            },
        };

        Error::new(kind, message).with_path(self.path())
    }

    /// Whether a script built with `cancelable!` stopped for a cancel.
    pub(super) fn was_cancelled(output: &Output) -> bool {
        output.status.code() == Some(CANCELLED)
    }

    /// The error a cancelled run of this call becomes.
    pub(super) fn cancelled(&self) -> Error {
        jobs::control::cancelled(self.about)
    }

    /// The stdout of a successful run, else the run's error.
    pub(super) fn check(&self, output: Output) -> Result<Vec<u8>> {
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(self.failure(&output))
        }
    }

    pub(super) fn error(&self, kind: ErrorKind, message: String) -> Error {
        Error::new(kind, message).with_path(self.path())
    }
}

/// What a finished run left behind.
pub(super) struct Output {
    pub(super) status: ExitStatus,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

impl Output {
    pub(super) fn stderr(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.stderr)
    }

    /// True when the run failed but sudo didn't refuse it: the program ran
    /// and exited non-zero.
    pub(super) fn program_failed(&self) -> bool {
        !self.status.success() && refusal(&self.stderr()) == ErrorKind::SudoFailed
    }
}

/// How often a watched run checks for a cancel while its program runs.
const WATCH_POLL: Duration = Duration::from_millis(25);

impl Sudo {
    /// Runs `call` as root, passing the password on stdin. Fails only when
    /// sudo can't be run at all; a run that exits non-zero is still an
    /// [`Output`].
    pub(super) fn run(&self, call: &Call) -> Result<Output> {
        let mut child = self.start(call)?;
        drop(child.stdin.take());

        let output = child.wait_with_output().map_err(|error| {
            call.error(
                ErrorKind::SudoFailed,
                format!("Unable to wait for sudo command: {error}"),
            )
        })?;

        Ok(Output {
            status: output.status,
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    /// Runs a script built with `cancelable!`, holding its stdin open while
    /// it runs. When this sudo's job is cancelled, it closes stdin, which
    /// stops the script's command; the run then exits with
    /// `script::CANCELLED`.
    ///
    /// The password is checked first, with nothing left open: sudo asks
    /// again after a wrong one, and with stdin held open it would wait.
    pub(super) fn run_watched(&self, call: &Call) -> Result<Output> {
        self.validate(call)?;
        let mut child = self.start(call)?;
        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take().map(drain);
        let stderr = child.stderr.take().map(drain);

        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => {
                    return Err(call.error(
                        ErrorKind::SudoFailed,
                        format!("Unable to wait for sudo command: {error}"),
                    ))
                }
            }

            if self.cancelled() {
                // Closing stdin cancels; the script may be gone already.
                drop(stdin.take());
            }

            thread::sleep(WATCH_POLL);
        };

        drop(stdin);

        Ok(Output {
            status,
            stdout: stdout.map(collect).unwrap_or_default(),
            stderr: stderr.map(collect).unwrap_or_default(),
        })
    }

    /// Checks the password with `sudo -v`, which runs nothing. A wrong
    /// password fails at once, as stdin is closed after it.
    fn validate(&self, call: &Call) -> Result<()> {
        let mut child = self.spawn(call, &["-v"], &[])?;
        drop(child.stdin.take());
        let output = child.wait_with_output().map_err(|error| {
            call.error(
                ErrorKind::SudoFailed,
                format!("Unable to wait for sudo: {error}"),
            )
        })?;
        let output = Output {
            status: output.status,
            stdout: Vec::new(),
            stderr: output.stderr,
        };
        if output.status.success() {
            Ok(())
        } else {
            Err(call.failure(&output))
        }
    }

    /// Starts `call` through sudo with the password written to its stdin,
    /// which is left open.
    fn start(&self, call: &Call) -> Result<Child> {
        let mut arguments = vec![OsStr::new(call.program)];
        arguments.extend(call.args.iter().map(OsString::as_os_str));
        self.spawn(call, &["--"], &arguments)
    }

    /// Starts sudo with `options`, then `arguments`, and writes the password
    /// to its stdin. `-k` makes sudo ignore a cached sign-in and check every
    /// password. Without it a wrong one worked for minutes after a right one.
    fn spawn(&self, call: &Call, options: &[&str], arguments: &[&OsStr]) -> Result<Child> {
        if self.password.is_empty() {
            return Err(call.error(
                ErrorKind::SudoNeedsPassword,
                "A sudo password is required.".to_string(),
            ));
        }

        let mut command = Command::new(&self.program);
        command
            // Rejection detection reads sudo's diagnostics, including on -v.
            .env("LC_ALL", "C")
            .args(["-S", "-k", "-p", ""])
            .args(options)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(folder) = call.within {
            command.current_dir(folder);
        }

        let mut child = command.spawn().map_err(|error| {
            let kind = if error.kind() == std::io::ErrorKind::NotFound {
                ErrorKind::SudoUnavailable
            } else {
                ErrorKind::SudoFailed
            };
            call.error(kind, format!("Unable to start sudo: {error}"))
        })?;

        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(self.password.as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
                .map_err(|error| {
                    call.error(
                        ErrorKind::SudoFailed,
                        format!("Unable to pass sudo password: {error}"),
                    )
                })?;
        }

        Ok(child)
    }

    /// Runs `call` and returns its stdout, or the error its failure becomes.
    pub(super) fn exec(&self, call: &Call) -> Result<Vec<u8>> {
        call.check(self.run(call)?)
    }

    /// Runs a `test` call: true when it holds, false when the test fails.
    /// Only `test`'s own "no", exit 1 with nothing said, is false; a test
    /// that couldn't be run is an error.
    pub(super) fn holds(&self, call: &Call) -> Result<bool> {
        let output = self.run(call)?;

        if output.status.success() {
            Ok(true)
        } else if output.status.code() == Some(1) && output.stderr().trim().is_empty() {
            Ok(false)
        } else {
            Err(call.failure(&output))
        }
    }

    /// Runs `call` through [`Sudo::run_watched`] and returns its stdout, or
    /// the error its failure or cancel becomes.
    pub(super) fn exec_watched(&self, call: &Call) -> Result<Vec<u8>> {
        let output = self.run_watched(call)?;

        if Call::was_cancelled(&output) {
            return Err(call.cancelled());
        }

        call.check(output)
    }

    /// Runs an archive tool so a cancel can stop it. A failure that says the
    /// tool can't be found becomes [`ErrorKind::Missing`], naming the tool.
    pub(super) fn exec_tool(&self, call: &Call) -> Result<()> {
        let output = self.run_watched(call)?;
        tool_result(call, output)
    }
}

/// What a finished archive tool run means: done, cancelled, the tool
/// missing ([`ErrorKind::Missing`]), or the run's failure.
pub(super) fn tool_result(call: &Call, output: Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }

    if Call::was_cancelled(&output) {
        return Err(call.cancelled());
    }

    let stderr = output.stderr();
    if output.program_failed()
        && (stderr.contains("No such file or directory") || stderr.contains("command not found"))
    {
        return Err(call.error(
            ErrorKind::Missing,
            format!(
                "The elevated archive operation requires the `{}` command.",
                call.shown
            ),
        ));
    }

    Err(call.failure(&output))
}

/// Reads all of `pipe` on a thread of its own, so a full stderr can't stall
/// the program while stdout is read.
fn drain(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn collect(reader: JoinHandle<Vec<u8>>) -> Vec<u8> {
    reader.join().unwrap_or_default()
}
