use super::*;
use crate::paths;
use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const ASKS: &str = "Authentication Required\nEnter password for share “media” on “nas”:\n";

/// Hands out gio's output one piece per read, the way it arrives while gio
/// waits on each prompt.
struct Pieces(VecDeque<Vec<u8>>);

impl Pieces {
    fn of(pieces: &[&str]) -> Self {
        Self(
            pieces
                .iter()
                .map(|piece| piece.as_bytes().to_vec())
                .collect(),
        )
    }
}

impl Read for Pieces {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let Some(piece) = self.0.pop_front() else {
            return Ok(0);
        };
        buffer[..piece.len()].copy_from_slice(&piece);
        Ok(piece.len())
    }
}

fn login(password: Option<&str>) -> Login {
    Login {
        user: Some("justin".to_string()),
        domain: Some("LAB".to_string()),
        password: password.map(str::to_string),
    }
}

fn converse(login: Login, pieces: &[&str]) -> (Option<MountFailure>, String) {
    let mut conversation = Conversation::new(login, Some(Vec::new()));
    let stopped = conversation.follow(Pieces::of(pieces));
    let sent = conversation.answers.take().unwrap_or_default();
    (stopped, String::from_utf8(sent).expect("answers are text"))
}

#[test]
fn prompts_are_read_with_or_without_a_default() {
    assert_eq!(Prompt::waiting_in("Password: "), Some(Prompt::Password));
    assert_eq!(
        Prompt::waiting_in("Domain [WORKGROUP]: "),
        Some(Prompt::Domain)
    );
    assert_eq!(Prompt::waiting_in("User [justin]: "), Some(Prompt::User));
    assert_eq!(Prompt::waiting_in("Choice: "), Some(Prompt::Choice));
    assert_eq!(Prompt::waiting_in("Password:"), None, "gio leaves a space");
    assert_eq!(Prompt::waiting_in("Pass"), None);
    assert_eq!(Prompt::waiting_in("Enter password for share: "), None);
}

#[test]
fn each_prompt_gets_its_part_of_the_login() {
    let asks = format!("{ASKS}User [justin]: ");
    let (stopped, sent) = converse(
        login(Some("secret")),
        &[&asks, "Domain [WORKGROUP]: ", "Password: ", "\n"],
    );

    assert_eq!(stopped, None);
    assert_eq!(sent, "justin\nLAB\nsecret\n");
}

#[test]
fn a_prompt_split_across_reads_is_still_answered() {
    let (stopped, sent) = converse(login(Some("secret")), &[ASKS, "Pass", "word: "]);

    assert_eq!(stopped, None);
    assert_eq!(sent, "secret\n");
}

#[test]
fn a_missing_domain_takes_gios_default() {
    let mut no_domain = login(Some("secret"));
    no_domain.domain = None;
    let (_, sent) = converse(no_domain, &[ASKS, "Domain [WORKGROUP]: ", "Password: "]);

    assert_eq!(sent, "\nsecret\n");
}

#[test]
fn a_second_password_prompt_means_the_login_was_refused() {
    let again = format!("\n{ASKS}Password: ");
    let (stopped, sent) = converse(login(Some("wrong")), &[ASKS, "Password: ", &again]);

    assert_eq!(stopped, Some(MountFailure::LoginRefused));
    assert_eq!(sent, "wrong\n", "the password is sent once");
}

#[test]
fn a_password_prompt_without_a_password_stops() {
    let (stopped, sent) = converse(login(None), &[ASKS, "Domain [WORKGROUP]: ", "Password: "]);

    assert_eq!(stopped, Some(MountFailure::PasswordNeeded));
    assert_eq!(sent, "LAB\n");
}

#[test]
fn a_question_stops_with_its_text_and_without_its_choices() {
    let asks = "The identity of the remote computer is unknown.\nAre you sure?\n[1] Log In Anyway\n[2] Cancel Login\nChoice: ";
    let (stopped, sent) = converse(login(Some("secret")), &[asks]);

    assert_eq!(
        stopped,
        Some(MountFailure::Question(
            "The identity of the remote computer is unknown. Are you sure?".to_string()
        ))
    );
    assert_eq!(sent, "");
}

#[test]
fn gio_errors_are_sorted_by_cause() {
    let read = |reason: &str| {
        MountFailure::from_gio_error(&format!(
            "gio: smb://justin@nas/media/: Failed to mount Windows share: {reason}\n"
        ))
    };

    assert_eq!(
        read("No route to host"),
        MountFailure::Unreachable("No route to host".to_string())
    );
    assert_eq!(
        read("Connection timed out"),
        MountFailure::Unreachable("Connection timed out".to_string())
    );
    assert_eq!(read("No such file or directory"), MountFailure::NotFound);
    assert_eq!(read("Permission denied"), MountFailure::LoginRefused);
    assert_eq!(
        read("Invalid argument"),
        MountFailure::Failed("Failed to mount Windows share: Invalid argument".to_string())
    );
    assert_eq!(
        MountFailure::from_gio_error(""),
        MountFailure::Failed("gio gave no reason".to_string())
    );
}

#[test]
fn logins_gio_cannot_read_are_refused_before_starting() {
    let mut long = login(Some(&"x".repeat(LONGEST_ANSWER + 1)));
    assert!(!long.sendable());
    long.password = Some("two\nlines".to_string());
    assert!(!long.sendable());
    assert!(login(Some(&"x".repeat(LONGEST_ANSWER))).sendable());
}

/// A stand-in for `gio`, written as a shell script in its own folder.
struct FakeGio {
    folder: PathBuf,
}

impl FakeGio {
    fn new(body: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("phyle-gio-mount-{}", paths::nonce(10)));
        fs::create_dir_all(&folder).expect("make the fake gio's folder");
        let script = folder.join("gio");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\n{body}",
                folder.join("args").display()
            ),
        )
        .expect("write the fake gio");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("make it runnable");
        Self { folder }
    }

    /// Asks for a domain and a password the way gio does, until the login
    /// is LAB and `right`.
    fn asking() -> Self {
        Self::new(
            r#"printf 'Authentication Required\nEnter password:\nDomain [WORKGROUP]: '
read -r domain || { echo; exit 2; }
while :; do
  printf 'Password: '
  read -r password || { echo; exit 2; }
  echo
  if [ "$domain" = LAB ] && [ "$password" = right ]; then exit 0; fi
  printf 'Authentication Required\nEnter password:\n'
done
"#,
        )
    }

    fn program(&self) -> PathBuf {
        self.folder.join("gio")
    }

    fn mount(&self, login: &Login, limit: Duration) -> Result<(), MountFailure> {
        mount_with(
            self.program().as_os_str(),
            "smb://justin@nas/media",
            login,
            limit,
        )
    }

    fn arguments(&self) -> String {
        fs::read_to_string(self.folder.join("args")).unwrap_or_default()
    }
}

impl Drop for FakeGio {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_right_login_mounts_and_the_password_stays_off_the_command_line() {
    let gio = FakeGio::asking();

    assert_eq!(gio.mount(&login(Some("right")), MOUNT_LIMIT), Ok(()));
    assert_eq!(gio.arguments(), "mount\nsmb://justin@nas/media\n");
}

#[test]
fn a_wrong_password_is_reported_as_refused() {
    let gio = FakeGio::asking();

    assert_eq!(
        gio.mount(&login(Some("wrong")), MOUNT_LIMIT),
        Err(MountFailure::LoginRefused)
    );
}

#[test]
fn gios_own_error_is_read_when_no_prompt_stopped_it() {
    let gio = FakeGio::new(
        "echo 'gio: smb://justin@nas/media/: Failed to mount Windows share: No route to host' >&2\nexit 2\n",
    );

    assert_eq!(
        gio.mount(&login(Some("right")), MOUNT_LIMIT),
        Err(MountFailure::Unreachable("No route to host".to_string()))
    );
}

#[test]
fn a_mount_that_takes_too_long_is_stopped() {
    let gio = FakeGio::new("exec sleep 30\n");
    let started = Instant::now();

    assert_eq!(
        gio.mount(&login(Some("right")), Duration::from_millis(300)),
        Err(MountFailure::TimedOut)
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_missing_gio_is_reported_as_not_started() {
    let missing = Path::new("/nonexistent/phyle/gio");

    assert!(matches!(
        mount_with(
            missing.as_os_str(),
            "smb://nas/media",
            &login(Some("right")),
            MOUNT_LIMIT
        ),
        Err(MountFailure::NotStarted(_))
    ));
}

#[test]
fn an_unsendable_login_never_starts_gio() {
    let gio = FakeGio::asking();
    let unsendable = login(Some("two\nlines"));

    assert_eq!(
        gio.mount(&unsendable, MOUNT_LIMIT),
        Err(MountFailure::LoginUnsendable)
    );
    assert_eq!(gio.arguments(), "", "gio was not run");
}

fn input_output_error() -> std::io::Error {
    std::io::Error::from_raw_os_error(libc::EIO)
}

#[test]
fn settling_waits_out_input_output_errors() {
    let mut reads = 0;
    let settled = settle_with(
        || {
            reads += 1;
            if reads < 3 {
                Err(input_output_error())
            } else {
                Ok(())
            }
        },
        Duration::from_secs(5),
        Duration::from_millis(1),
    );

    assert!(settled);
    assert_eq!(reads, 3);
}

#[test]
fn settling_returns_at_once_on_any_other_outcome() {
    let mut reads = 0;
    let settled = settle_with(
        || {
            reads += 1;
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        },
        Duration::from_secs(5),
        Duration::from_millis(1),
    );

    assert!(!settled);
    assert_eq!(reads, 1, "a missing folder is not waited on");
}

#[test]
fn settling_gives_up_at_its_limit() {
    let started = Instant::now();
    let settled = settle_with(
        || Err(input_output_error()),
        Duration::from_millis(200),
        Duration::from_millis(10),
    );

    assert!(!settled);
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert!(started.elapsed() < Duration::from_secs(5));
}
