use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;

use crate::backend::sudo::runner::{refusal, Call, Output};
use crate::error::ErrorKind;

/// A finished run that exited with `code` and printed `stderr`.
pub(super) fn exited(code: i32, stderr: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: b"printed".to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

#[test]
fn sudo_errors_about_the_sudoers_file_are_forbidden() {
    assert_eq!(
        refusal("justin is not in the sudoers file.  This incident will be reported."),
        ErrorKind::SudoForbidden
    );
    assert_eq!(
        refusal("Sorry, user justin may not run sudo on host."),
        ErrorKind::SudoForbidden
    );
    assert_eq!(
        refusal("USER IS NOT IN THE SUDOERS FILE"),
        ErrorKind::SudoForbidden
    );
}

#[test]
fn a_forbidden_message_wins_over_an_auth_message() {
    assert_eq!(
        refusal("Sorry, try again.\njustin is not in the sudoers file."),
        ErrorKind::SudoForbidden
    );
}

#[test]
fn the_no_new_privileges_flag_makes_sudo_unavailable() {
    assert_eq!(
        refusal(
            "sudo: The \"no new privileges\" flag is set, which prevents sudo from running as root."
        ),
        ErrorKind::SudoUnavailable
    );
}

#[test]
fn rejected_or_missing_passwords_are_auth_failures() {
    for stderr in [
        "Sorry, try again.",
        "sudo: 1 incorrect password attempt",
        "sudo: 3 incorrect password attempts",
        "sudo: pam_unix(sudo:auth): authentication failure",
        "sudo: a password is required",
        "sudo: no password was provided",
        "sudo: conversation failed",
        "SORRY, TRY AGAIN.",
    ] {
        assert_eq!(refusal(stderr), ErrorKind::SudoRejected, "{stderr}");
    }
}

#[test]
fn a_programs_own_try_again_is_its_failure_not_a_rejected_password() {
    assert_eq!(
        refusal("cp: cannot create regular file 'x': Resource temporarily unavailable, try again"),
        ErrorKind::SudoFailed
    );
    assert_eq!(
        refusal("tar: authentication failure, try again"),
        ErrorKind::SudoFailed
    );
}

#[test]
fn any_other_sudo_error_is_a_generic_failure() {
    assert_eq!(
        refusal("rm: cannot remove 'x': Operation not permitted"),
        ErrorKind::SudoFailed
    );
    assert_eq!(refusal(""), ErrorKind::SudoFailed);
    assert_eq!(
        refusal("sudo: unable to resolve host box"),
        ErrorKind::SudoFailed
    );
}

#[test]
fn a_failed_run_is_worded_from_sudo_or_from_the_programs_stderr() {
    let call = Call::new("rm").about(Path::new("/srv/x"));

    let rejected = call.failure(&exited(1, "Sorry, try again.\n"));
    assert_eq!(rejected.kind, ErrorKind::SudoRejected);
    assert_eq!(rejected.message, "The sudo password was not accepted.");
    assert_eq!(rejected.path.as_deref(), Some("/srv/x"));

    let forbidden = call.failure(&exited(1, "justin is not in the sudoers file."));
    assert_eq!(forbidden.kind, ErrorKind::SudoForbidden);
    assert_eq!(
        forbidden.message,
        "The current user is not allowed to run sudo."
    );

    let failed = call.failure(&exited(1, "  rm: cannot remove 'x'\n"));
    assert_eq!(failed.kind, ErrorKind::SudoFailed);
    assert_eq!(
        failed.message,
        "rm failed while running with sudo: rm: cannot remove 'x'"
    );

    let silent = Call::new("test").failure(&exited(1, " \n"));
    assert_eq!(silent.message, "test failed while running with sudo.");
    assert_eq!(silent.path, None);

    assert_eq!(call.check(exited(0, "")).expect("success"), b"printed");
    assert_eq!(
        call.check(exited(2, "boom")).expect_err("failure").message,
        "rm failed while running with sudo: boom"
    );
}

#[test]
fn only_a_failure_sudo_did_not_refuse_is_the_programs_own() {
    assert!(exited(1, "").program_failed());
    assert!(exited(2, "test: too many arguments").program_failed());
    assert!(!exited(0, "").program_failed());
    assert!(!exited(1, "Sorry, try again.").program_failed());
    assert!(!exited(1, "no new privileges").program_failed());
}
