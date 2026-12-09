//! The search command.

use tauri::{AppHandle, State};

use crate::error::Result;
use crate::jobs::{JobCtx, Jobs};
use crate::remote::Remotes;
use crate::search::{self, NameIndex, SearchOptions, SearchResults};

#[tauri::command]
#[specta::specta]
pub async fn search_run(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    root: String,
    query: String,
    options: Option<SearchOptions>,
    job_id: Option<String>,
    remotes: State<'_, Remotes>,
    index: State<'_, NameIndex>,
) -> Result<SearchResults> {
    let job = JobCtx::new(app, jobs.inner().clone(), job_id);
    let _guard = job.guard();
    search::run(&job, &remotes, &index, root, query, options).await
}
