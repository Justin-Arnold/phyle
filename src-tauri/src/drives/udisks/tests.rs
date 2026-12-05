//! Tests for udisksctl's output, unlock failures and the key file.

use super::*;

#[test]
fn an_unlock_reply_yields_the_cleartext_device() {
    assert_eq!(
        cleartext_in("Unlocked /dev/sdb1 as /dev/dm-3.\n"),
        Some("/dev/dm-3".to_string())
    );
}

#[test]
fn udisks_unlock_output_yields_the_first_device_after_as() {
    assert_eq!(
        cleartext_in("Unlocked /dev/sdb1 as /dev/dm-3."),
        Some("/dev/dm-3".to_string())
    );
    assert_eq!(
        cleartext_in("Unlocked /dev/sdb1 as /dev/dm-3... done\n"),
        Some("/dev/dm-3".to_string())
    );
    assert_eq!(
        cleartext_in("Unlocked /dev/sdb1 as /dev/dm-3 as /dev/dm-4"),
        Some("/dev/dm-3".to_string())
    );
}

#[test]
fn udisks_unlock_output_without_a_dev_path_after_as_yields_nothing() {
    assert_eq!(cleartext_in(""), None);
    assert_eq!(cleartext_in("Unlocked /dev/sdb1"), None);
    assert_eq!(cleartext_in("Unlocked /dev/sdb1 as dm-3."), None);
    assert_eq!(cleartext_in("Unlocked /dev/sdb1 as \n"), None);
}

#[test]
fn a_refused_luks_passphrase_reads_as_rejected() {
    let error = unlock_failed(
        "/dev/sdb1",
        "Error unlocking /dev/sdb1: Failed to activate device: Incorrect passphrase.",
    );

    assert_eq!(error.kind, ErrorKind::UnlockRejected);
    assert_eq!(
        error.message,
        "The encrypted volume password was not accepted."
    );
}

#[test]
fn unlock_failures_are_classified_by_their_udisks_message() {
    for detail in [
        "No key available with this passphrase",
        "not a valid passphrase",
        "AUTHENTICATION FAILED",
        "Failed to activate device: Operation not permitted",
    ] {
        let error = unlock_failed("/dev/sdb1", detail);
        assert_eq!(error.kind, ErrorKind::UnlockRejected, "{detail}");
        assert_eq!(
            error.message,
            "The encrypted volume password was not accepted."
        );
        assert_eq!(error.path.as_deref(), Some("/dev/sdb1"));
    }

    let busy = unlock_failed("/dev/sdb1", "Device is busy");
    assert_eq!(busy.kind, ErrorKind::Drive);
    assert_eq!(
        busy.message,
        "Unable to unlock the encrypted volume: Device is busy"
    );

    let silent = unlock_failed("/dev/sdb1", "");
    assert_eq!(silent.kind, ErrorKind::Drive);
    assert_eq!(silent.message, "Unable to unlock the encrypted volume.");
}

#[test]
fn device_paths_outside_dev_are_refused_after_trimming() {
    assert_eq!(checked("  /dev/sdb1 ").expect("device"), "/dev/sdb1");

    let error = checked(" /tmp/disk ").expect_err("not a device");
    assert_eq!(error.kind, ErrorKind::InvalidPath);
    assert_eq!(error.message, "Volume device path must start with /dev/.");
    assert_eq!(error.path.as_deref(), Some("/tmp/disk"));
}

#[test]
fn a_key_file_is_private_holds_the_password_and_goes_when_dropped() {
    use std::os::unix::fs::PermissionsExt;

    let key = KeyFile::write("secret", "/dev/sdb1").expect("key file");
    let path = key.0.clone();

    assert_eq!(std::fs::read_to_string(&path).expect("read key"), "secret");
    assert_eq!(
        std::fs::metadata(&path)
            .expect("key metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    drop(key);
    assert!(!path.exists());
}
