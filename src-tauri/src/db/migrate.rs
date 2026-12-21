//! SQLite's user_version counts the ordered migrations. Never edit a shipped migration.
//! New versions after V3 must register both directions together.
use super::query::{self, with_tx, Context, Fault, Sql};
use rusqlite::Connection;

pub(super) const UPGRADES: &[&str] = &[
    include_str!("migrations/001_initial.up.sql"),
    include_str!("migrations/002_journal.up.sql"),
    include_str!("migrations/003_file_favourites.up.sql"),
];
pub(super) const BASE: usize = UPGRADES.len();
const ACTION: &str = "Unable to migrate app store";
const TARGET: &str = "migration:previous";

type LossCheck = fn(&Connection) -> Sql<Option<String>>;

#[derive(Clone, Copy)]
pub(super) struct Pair {
    pub up: &'static str,
    pub down: &'static str,
    /// Check the data on the working copy before each down step. None means lossless.
    pub losses: Option<LossCheck>,
}

pub(super) const PAIRS: &[Pair] = &[Pair {
    up: include_str!("migrations/004_group_shortcuts.up.sql"),
    down: include_str!("migrations/004_group_shortcuts.down.sql"),
    losses: Some(shortcut_losses),
}];

fn shortcut_losses(conn: &Connection) -> Sql<Option<String>> {
    let count: i64 = conn
        .query_row(
            "SELECT count(*) - count(DISTINCT path) FROM bookmarks",
            [],
            |r| r.get(0),
        )
        .ctx(ACTION)?;
    Ok((count > 0).then(|| {
        let noun = if count == 1 { "shortcut" } else { "shortcuts" };
        format!("{count} extra {noun} will be removed. Only one shortcut per path can be kept, preferring Favorites. Files are unaffected.")
    }))
}
pub(super) const CURRENT: usize = BASE + PAIRS.len();

pub(super) fn version(conn: &Connection) -> Sql<usize> {
    conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
        .map(|v| v.max(0) as usize)
        .ctx(ACTION)
}

pub(super) fn fresh(conn: &Connection) -> Sql<bool> {
    conn.query_row(
        "SELECT (SELECT user_version FROM pragma_user_version) = 0
        AND NOT EXISTS (SELECT 1 FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*')",
        [],
        |r| r.get(0),
    )
    .ctx(ACTION)
}

pub(super) fn has_table(conn: &Connection, name: &str) -> Sql<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
        [name],
        |r| r.get(0),
    )
    .ctx(ACTION)
}

/// Only a recognised pre-Phyle store may be moved aside. Never replace an
/// unknown or damaged database just because its meta table is missing.
pub(super) fn predates_schema(conn: &Connection) -> Sql<bool> {
    Ok(version(conn)? == 1 && !has_table(conn, "meta")? && has_table(conn, "settings_kv")?)
}

pub(super) fn create(conn: &Connection) -> Sql<()> {
    with_tx(conn, ACTION, |tx| {
        tx.execute_batch(include_str!("schema.sql")).ctx(ACTION)?;
        tx.pragma_update(None, "user_version", CURRENT as i64)
            .ctx(ACTION)?;
        query::put_json(
            tx,
            &super::PrefKey::UiChangelog.slot(),
            &serde_json::json!({ "highest": env!("CARGO_PKG_VERSION"), "since": null }),
        )
    })
}

pub(super) fn upgrade(conn: &Connection) -> Sql<()> {
    apply(conn, PAIRS)
}

/// One transaction covers the entire jump, including its original version.
pub(super) fn apply(conn: &Connection, pairs: &[Pair]) -> Sql<()> {
    let from = version(conn)?;
    let to = BASE + pairs.len();
    if from > to {
        return Err(Fault::Store(
            "The app store was written by a newer version of Phyle.".into(),
        ));
    }
    if from == to {
        return Ok(());
    }
    with_tx(conn, ACTION, |tx| {
        for (index, sql) in UPGRADES
            .iter()
            .copied()
            .chain(pairs.iter().map(|p| p.up))
            .enumerate()
            .skip(from)
        {
            if !already_made(tx, index)? {
                tx.execute_batch(sql).ctx(ACTION)?;
            }
            tx.pragma_update(None, "user_version", (index + 1) as i64)
                .ctx(ACTION)?;
        }
        clear_target(tx)?;
        if from >= BASE {
            query::meta_put(tx, TARGET, &from.to_string()).ctx(ACTION)?;
        }
        Ok(())
    })
}

pub(super) fn target(conn: &Connection) -> Sql<Option<usize>> {
    Ok(query::meta_get(conn, TARGET)
        .ctx(ACTION)?
        .and_then(|v| v.parse().ok()))
}

pub(super) fn clear_target(conn: &Connection) -> Sql<()> {
    conn.execute("DELETE FROM meta WHERE key=?1", [TARGET])
        .ctx(ACTION)?;
    Ok(())
}

/// Run only on a separate copy. The older build never executes supplied SQL.
pub(super) fn reverse(copy: &Connection, to: usize, pairs: &[Pair]) -> Sql<Vec<String>> {
    let from = version(copy)?;
    if from != BASE + pairs.len() || !(BASE..from).contains(&to) {
        return Err(Fault::Store(
            "No downgrade path to that database version.".into(),
        ));
    }
    with_tx(copy, ACTION, |tx| {
        let mut losses = Vec::new();
        for v in (to..from).rev() {
            let step = &pairs[v - BASE];
            if let Some(check) = step.losses {
                if let Some(reason) = check(tx)? {
                    losses.push(reason);
                }
            }
            tx.execute_batch(step.down).ctx(ACTION)?;
            tx.pragma_update(None, "user_version", v as i64)
                .ctx(ACTION)?;
        }
        clear_target(tx)?;
        Ok(losses)
    })
}
/// Whether upgrade `index` was already made to a file whose version says
/// otherwise. Check the columns changed by the journal rebuild and file favourites.
fn already_made(conn: &Connection, index: usize) -> Sql<bool> {
    if index == 2 {
        return conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('bookmarks') WHERE name = 'is_file')",
            [],
            |row| row.get(0),
        ).ctx(ACTION);
    }
    if index != 1 {
        return Ok(false);
    }
    let has_payload: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('journal') WHERE name = 'payload')",
            [],
            |row| row.get(0),
        )
        .ctx(ACTION)?;
    Ok(!has_payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn generated() -> String {
        let conn = Connection::open_in_memory().unwrap();
        upgrade(&conn).unwrap();
        let objects = query::query_all::<String, Vec<_>>(
            &conn,
            "SELECT sql FROM sqlite_schema
             WHERE sql IS NOT NULL AND name NOT GLOB 'sqlite_*' ORDER BY rowid",
            [],
            |row| row.get(0),
        )
        .unwrap();
        format!(
            "-- Generated from migrations by npm run db:generate. Do not edit by hand.\n\n{};\n",
            objects.join(";\n\n")
        )
    }

    #[test]
    #[ignore = "use npm run db:generate to update the checked-in file"]
    fn generate_schema() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/src/db/schema.sql"),
            generated(),
        )
        .unwrap();
    }

    #[test]
    fn every_migration_is_registered() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/db/migrations");
        let mut paths: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        let mut files = paths.into_iter();
        for (index, up) in UPGRADES
            .iter()
            .copied()
            .chain(PAIRS.iter().map(|p| p.up))
            .enumerate()
        {
            let down = (index >= BASE).then(|| files.next().expect("Missing down migration"));
            let path = files.next().expect("Missing up migration");
            let name = path.file_name().unwrap().to_str().unwrap();
            assert!(name.starts_with(&format!("{:03}_", index + 1)) && name.ends_with(".up.sql"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), up);
            if let Some(down) = down {
                assert_eq!(
                    down,
                    path.with_file_name(name.replace(".up.sql", ".down.sql"))
                );
                assert_eq!(
                    std::fs::read_to_string(down).unwrap(),
                    PAIRS[index - BASE].down
                );
            }
        }
        assert!(files.next().is_none(), "Unregistered migration");
    }

    #[test]
    fn schema_is_current() {
        assert_eq!(
            generated(),
            include_str!("schema.sql"),
            "Run npm run db:generate and commit schema.sql"
        );
        let direct = Connection::open_in_memory().unwrap();
        create(&direct).unwrap();
        let replay = Connection::open_in_memory().unwrap();
        upgrade(&replay).unwrap();
        let objects = |db: &Connection| {
            query::query_all::<(String, String, Option<String>), Vec<_>>(
                db,
                "SELECT type,name,sql FROM sqlite_schema ORDER BY type,name",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(objects(&direct), objects(&replay));
        assert_eq!(version(&direct).unwrap(), version(&replay).unwrap());
    }
}
