use super::*;
use crate::backend::scratch::Scratch;

fn command(script: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    command
}

fn wait(captures: &Captures) {
    let start = Instant::now();
    while captures.active() > 0 {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn each_run_has_private_session_output_and_only_a_summary_survives() {
    let folder = Scratch::new("tool-runs");
    let db = Db::open_scratch(folder.join("history.db")).unwrap();
    let tools = Captures::default();
    let first = tools
        .start(
            command("printf private-1"),
            "Test".into(),
            db.clone(),
            || {},
        )
        .unwrap();
    let second = tools
        .start(
            command("printf private-2 >&2; exit 9"),
            "Test".into(),
            db.clone(),
            || {},
        )
        .unwrap();
    wait(&tools);
    assert_ne!(first, second);
    assert_eq!(tools.page(&first, None).unwrap().text, "private-1");
    assert_eq!(tools.page(&second, None).unwrap().text, "private-2");
    assert!(tools.list()[0].failed);
    let page = db.journal_list(120).unwrap();
    assert_eq!(page.entries.len(), 2);
    for row in page.entries {
        assert_eq!(row.label, "Test");
        assert!(row.path.is_none());
        assert!(row.detail.starts_with("Exit "));
        assert!(!format!("{row:?}").contains("private"));
    }
    assert!(db.interrupted_jobs().unwrap().is_empty());
    assert!(Captures::default().list().is_empty());
}

#[test]
fn shutdown_stops_and_does_not_replay_commands() {
    let folder = Scratch::new("tool-stop");
    let db = Db::open_scratch(folder.join("history.db")).unwrap();
    let tools = Captures::default();
    tools
        .start(command("sleep 10"), "Slow".into(), db.clone(), || {})
        .unwrap();
    tools.shutdown();
    assert_eq!(tools.active(), 0);
    assert!(!tools.list()[0].failed);
    assert_eq!(db.journal_list(10).unwrap().entries[0].status, "cancelled");
    assert!(tools.list()[0]
        .result
        .as_ref()
        .unwrap()
        .starts_with("Stopped"));
    assert!(db.interrupted_jobs().unwrap().is_empty());
    assert!(tools
        .start(command("true"), "Late".into(), db, || {})
        .is_err());
}

#[test]
fn output_follows_committed_clear_and_prune_instead_of_the_displayed_page() {
    let folder = Scratch::new("tool-history");
    let db = Db::open_scratch(folder.join("history.db")).unwrap();
    let tools = Captures::default();
    let run = || {
        tools
            .start(command("printf done"), "Test".into(), db.clone(), || {})
            .unwrap()
    };
    let id = run();
    wait(&tools);
    let add = || {
        db.journal_log(LogLine {
            operation: "example".into(),
            label: "Action".into(),
            detail: String::new(),
            path: None,
            failed: false,
        })
        .unwrap()
    };
    thread::sleep(Duration::from_millis(3));
    for _ in 0..125 {
        add();
    }
    assert!(!db
        .journal_list(120)
        .unwrap()
        .entries
        .iter()
        .any(|e| e.label == "Test"));
    tools.reconcile(&db);
    assert_eq!(tools.page(&id, None).unwrap().text, "done");
    for _ in 0..80 {
        add();
    }
    tools.reconcile(&db);
    assert!(tools.page(&id, None).is_none());
    let other = run();
    wait(&tools);
    let active = tools
        .start(command("sleep 10"), "Active".into(), db.clone(), || {})
        .unwrap();
    db.journal_clear(120).unwrap();
    tools.reconcile(&db);
    assert!(tools.page(&other, None).is_none());
    assert!(tools.page(&active, None).is_some());
    tools.shutdown();
}
