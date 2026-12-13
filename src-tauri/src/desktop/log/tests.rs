use std::time::{Duration, UNIX_EPOCH};

use super::{note, stamp};

#[test]
fn stamps_times_in_utc() {
    assert_eq!(stamp(UNIX_EPOCH), "1970-01-01 00:00:00 UTC");
    // 2026-12-13 07:50:31 UTC.
    assert_eq!(
        stamp(UNIX_EPOCH + Duration::from_secs(1_797_148_231)),
        "2026-12-13 07:50:31 UTC"
    );
    // A leap day, and the last second of a year.
    assert_eq!(
        stamp(UNIX_EPOCH + Duration::from_secs(951_782_400)),
        "2000-02-29 00:00:00 UTC"
    );
    assert_eq!(
        stamp(UNIX_EPOCH + Duration::from_secs(1_735_689_599)),
        "2024-12-31 23:59:59 UTC"
    );
}

#[test]
fn notes_add_lines_to_the_log() {
    let folder = std::env::temp_dir().join(format!("phyle-log-{}", crate::paths::nonce(10)));
    std::fs::create_dir_all(&folder).expect("a folder");
    let file = folder.join("phyle.log");

    note(Some(&file), "first");
    note(Some(&file), "second");

    let text = std::fs::read_to_string(&file).expect("the log");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with(" UTC first"), "{}", lines[0]);
    assert!(lines[1].ends_with(" UTC second"), "{}", lines[1]);
    let _ = std::fs::remove_dir_all(&folder);
}
