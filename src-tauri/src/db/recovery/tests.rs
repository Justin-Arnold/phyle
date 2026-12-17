//! Backup and recovery tests use a private data folder per test.
use super::*;
use crate::db::Db;
use std::fs;
use std::os::unix::fs::PermissionsExt;

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("phyle-upgrade-{}", files::id()));
        files::directory(&dir, true).unwrap();
        Self(dir.join("phyle.db"))
    }
    fn open(&self) -> Db {
        Db::open_scratch(self.0.clone()).unwrap()
    }
    fn dir(&self) -> &Path {
        self.0.parent().unwrap()
    }
    fn raw(&self) -> Connection {
        Connection::open(&self.0).unwrap()
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.dir());
    }
}

#[test]
fn unversioned_settings_are_backed_up() {
    let p = Profile::new();
    p.raw()
        .execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        INSERT INTO meta VALUES ('ui:settings', '{}');",
        )
        .unwrap();
    drop(p.open());
    let file = fs::read_dir(backups::local(&p.0))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let saved = files::read_only(&file).unwrap();
    files::verify(&saved, 0).unwrap();
    assert_eq!(
        crate::db::query::meta_get(&saved, "ui:settings")
            .unwrap()
            .as_deref(),
        Some("{}")
    );
}
