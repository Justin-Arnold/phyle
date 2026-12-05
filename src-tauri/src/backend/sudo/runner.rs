//! Running one program as root through `sudo -S`: the call to make, what the
//! run printed, and the error a failed run becomes.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use super::Sudo;
use crate::error::{Error, ErrorKind, Result};

/// Phrases in sudo's stderr that say why it refused, checked in this order.
/// Nothing matching means the program itself failed.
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

    REFUSALS
        .iter()
        .find(|(_, phrases)| phrases.iter().any(|phrase| lower.contains(phrase)))
        .map_or(ErrorKind::SudoFailed, |(kind, _)| *kind)
}

/// One program to run as root, its arguments, the folder to run it in, and
/// the path its errors name.
pub(super) struct Call<'a> {
    program: &'static str,
    args: Vec<OsString>,
    about: Option<&'a Path>,
    within: Option<&'a Path>,
}

impl<'a> Call<'a> {
    pub(super) fn new(program: &'static str) -> Self {
        Self {
            program,
            args: Vec::new(),
            about: None,
            within: None,
        }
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
                "" => format!("{} failed while running with sudo.", self.program),
                detail => format!("{} failed while running with sudo: {detail}", self.program),
            },
        };

        Error::new(kind, message).with_path(self.path())
    }

    /// The stdout of a successful run, else the run's error.
    pub(super) fn check(&self, output: Output) -> Result<Vec<u8>> {
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(self.failure(&output))
        }
    }

    fn error(&self, kind: ErrorKind, message: String) -> Error {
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

impl Sudo {
    /// Runs `call` as root, passing the password on stdin. Fails only when
    /// sudo can't be run at all; a run that exits non-zero is still an
    /// [`Output`].
    pub(super) fn run(&self, call: &Call) -> Result<Output> {
        if self.password.is_empty() {
            return Err(call.error(
                ErrorKind::SudoNeedsPassword,
                "A sudo password is required.".to_string(),
            ));
        }

        let mut command = Command::new("sudo");
        command
            .args(["-S", "-p", "", "--", call.program])
            .args(&call.args)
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

    /// Runs `call` and returns its stdout, or the error its failure becomes.
    pub(super) fn exec(&self, call: &Call) -> Result<Vec<u8>> {
        call.check(self.run(call)?)
    }

    /// Runs a `test` call: true when it holds, false when the test fails.
    pub(super) fn holds(&self, call: &Call) -> Result<bool> {
        let output = self.run(call)?;

        if output.status.success() {
            Ok(true)
        } else if output.program_failed() {
            Ok(false)
        } else {
            Err(call.failure(&output))
        }
    }

    /// Runs an archive tool. A failure that says the tool can't be found
    /// becomes [`ErrorKind::Missing`], naming the tool.
    pub(super) fn exec_tool(&self, call: &Call) -> Result<()> {
        let output = self.run(call)?;

        if output.status.success() {
            return Ok(());
        }

        let stderr = output.stderr();
        if output.program_failed()
            && (stderr.contains("No such file or directory")
                || stderr.contains("command not found"))
        {
            return Err(call.error(
                ErrorKind::Missing,
                format!(
                    "The elevated archive operation requires the `{}` command.",
                    call.program
                ),
            ));
        }

        Err(call.failure(&output))
    }
}
