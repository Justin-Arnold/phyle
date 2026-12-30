//! Noninteractive, session-only tools. These never enter the file job queue.
mod archive;
mod output;
mod process;

use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::db::{Db, LogLine};
use crate::error::{Error, ErrorKind, Result};
use crate::paths;
pub use output::OutputPage;
use output::{Limits, Output};
use process::Process;

#[derive(Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolRun {
    id: String,
    name: String,
    stopping: bool,
    result: Option<String>,
    failed: bool,
    journal_id: Option<String>,
}

struct Run {
    info: ToolRun,
    output: Output,
}

#[derive(Default)]
struct Session {
    runs: Vec<Run>,
    order: u64,
    limits: Limits,
    closing: bool,
}

impl Session {
    fn trim(&mut self) {
        output::trim(
            self.runs.iter_mut().map(|r| &mut r.output).collect(),
            self.limits,
        );
    }

    fn find(&mut self, id: &str) -> Option<&mut Run> {
        self.runs.iter_mut().find(|r| r.info.id == id)
    }
}

#[derive(Clone, Default)]
pub struct Captures(Arc<Mutex<Session>>);

impl Captures {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn limits(&self, per_run: u32, session: u32, disk: u32) {
        let mut state = self.session();
        state.limits = Limits {
            per_run: per_run.clamp(1, 256) as usize * 1_000_000,
            session: session.clamp(1, 1024) as usize * 1_000_000,
            disk: disk.min(512) as usize * 1_000_000,
        };
        state.trim();
    }

    pub fn list(&self) -> Vec<ToolRun> {
        self.session()
            .runs
            .iter()
            .rev()
            .map(|r| r.info.clone())
            .collect()
    }

    pub fn active(&self) -> usize {
        self.session()
            .runs
            .iter()
            .filter(|r| r.info.result.is_none())
            .count()
    }

    pub fn stop(&self, id: &str) {
        if let Some(run) = self.session().find(id) {
            run.info.stopping = run.info.result.is_none();
        }
    }

    pub fn page(&self, id: &str, until: Option<usize>) -> Option<OutputPage> {
        self.session().find(id).map(|r| r.output.page(until))
    }

    /// Only test IDs already linked when this read began. A concurrently
    /// finishing command checks its own new summary after linking it.
    pub fn reconcile(&self, db: &Db) {
        let mut removed: std::collections::HashSet<_> = self
            .session()
            .runs
            .iter()
            .filter_map(|r| r.info.journal_id.clone())
            .collect();
        if removed.is_empty() {
            return;
        }
        let Ok(kept) = db.tool_history() else {
            return;
        };
        removed.retain(|id| !kept.contains(id));
        if !removed.is_empty() {
            self.session().runs.retain(|r| {
                r.info
                    .journal_id
                    .as_ref()
                    .is_none_or(|id| !removed.contains(id))
            });
        }
    }

    pub fn shutdown(&self) {
        {
            let mut session = self.session();
            session.closing = true;
            for run in &mut session.runs {
                run.info.stopping = run.info.result.is_none();
            }
        }
        let start = Instant::now();
        while self.active() > 0 && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(15));
        }
    }

    pub fn start(
        &self,
        command: Command,
        name: String,
        db: Db,
        changed: impl FnOnce() + Send + 'static,
    ) -> Result<String> {
        let mut session = self.session();
        if session.closing || name.trim().is_empty() {
            return Err(Error::new(ErrorKind::Tool, "Cannot start this tool."));
        }
        let started = Instant::now();
        let process = Process::spawn(command)
            .map_err(|e| Error::new(ErrorKind::Tool, format!("Could not run the command: {e}")))?;
        let id = paths::nonce(24);
        let info = ToolRun {
            id: id.clone(),
            name: name.clone(),
            result: None,
            journal_id: None,
            failed: false,
            stopping: false,
        };
        session.runs.push(Run {
            info,
            output: Output::default(),
        });
        drop(session);

        let handle = self.clone();
        let key = id.clone();
        thread::spawn(move || {
            let outcome = process.drain(|bytes| handle.append(&key, bytes));
            let cancelled = matches!(outcome, Ok((_, true)));
            let (status, failed) = match outcome {
                Ok((_, true)) => ("Stopped".to_owned(), false),
                Ok((exit, false)) => {
                    let status = match exit.code() {
                        Some(code) => format!("Exit {code}"),
                        None => format!("Signal {}", exit.signal().unwrap_or_default()),
                    };
                    (status, !exit.success())
                }
                Err(_) => ("Output interrupted".to_owned(), true),
            };
            let detail = format!("{status} · {} ms", started.elapsed().as_millis());
            // Only a summary crosses the persistence boundary.
            let line = LogLine {
                operation: "custom-tool".into(),
                label: name,
                detail: detail.clone(),
                path: None,
                failed,
            };
            let saved = db.log_outcome(line, cancelled);
            if let Some(run) = handle.session().find(&key) {
                run.info.result = Some(detail);
                run.info.failed = failed;
                run.info.stopping = false;
                run.info.journal_id = saved.ok().map(|entry| entry.id);
            }
            handle.reconcile(&db);
            changed();
        });
        Ok(id)
    }

    fn append(&self, id: &str, bytes: &[u8]) -> bool {
        let mut session = self.session();
        let order = session.order;
        let Some(run) = session.find(id) else {
            return true;
        };
        let stop = run.info.stopping;
        if !bytes.is_empty() {
            run.output.append(order, bytes);
            session.order += 1;
            session.trim();
        }
        stop
    }
}

#[cfg(test)]
mod tests;
