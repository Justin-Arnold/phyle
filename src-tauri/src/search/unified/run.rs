//! Running a search: [`run`] picks the walker, and the [`Sweep`] every walker
//! feeds counts, filters, matches and collects what it meets, and reports.

use std::ops::ControlFlow;

use crate::error::Result;
use crate::jobs::{self, JobCtx};
use crate::remote::{RemoteRef, Remotes};
use crate::search::category::Category;
use crate::search::events::{Counts, Reporter};
use crate::search::index::{Capture, NameIndex};
use crate::search::names::NameMatcher;
use crate::search::text::LineHit;
use crate::search::walk::{search_local, search_remote, Candidate};

use super::hit::{Hit, SearchResults};
use super::merge::HitList;
use super::options::SearchOptions;
use super::plan::Plan;

/// Searches under `root` for `query`, sending batches of results to the UI
/// as they are found.
pub async fn run(
    job: &JobCtx,
    remotes: &Remotes,
    index: &NameIndex,
    root: String,
    query: String,
    options: Option<SearchOptions>,
) -> Result<SearchResults> {
    let plan = Plan::new(options.unwrap_or_default(), &query)?;

    if let Some(start) = RemoteRef::parse(&root) {
        return search_remote(job, remotes, index, &root, start, &plan).await;
    }

    let job = job.clone();
    let index = index.clone();
    jobs::blocking(move || search_local(&job, &index, &root, &plan)).await
}

/// One search in progress, fed the candidates of a walk one at a time.
///
/// For each candidate a walker calls [`admit`](Self::admit), then, if it
/// passed, reads its content and calls [`settle`](Self::settle), and then
/// [`tick`](Self::tick). It ends with [`finish`](Self::finish).
pub(crate) struct Sweep<'a> {
    job: &'a JobCtx,
    plan: &'a Plan,
    /// `None` when names are not matched.
    names: Option<NameMatcher>,
    hits: HitList,
    counts: Counts,
    reporter: Reporter<'a>,
    /// `None` when this walk's candidates are not kept for the index.
    capture: Option<Capture<'a>>,
}

impl<'a> Sweep<'a> {
    /// Starts the search of `root`, the scan stored in `index` under `key`.
    /// When there is nothing to match, or a name-only search finds the scan
    /// still fresh in the index, the search is done here with no walk.
    pub(crate) fn open(
        job: &'a JobCtx,
        root: &'a str,
        plan: &'a Plan,
        index: &'a NameIndex,
        key: String,
    ) -> Result<ControlFlow<SearchResults, Self>> {
        if plan.is_idle() {
            return Ok(ControlFlow::Break(
                Self::new(job, root, plan, None).finish(),
            ));
        }

        if plan.names_only() {
            if let Some(candidates) = index.lookup(&key) {
                return Self::new(job, root, plan, None)
                    .replay(candidates)
                    .map(ControlFlow::Break);
            }
        }

        let capture = plan.names_only().then(|| Capture::new(index, key));
        let mut sweep = Self::new(job, root, plan, capture);
        sweep.report(true);
        Ok(ControlFlow::Continue(sweep))
    }

    fn new(job: &'a JobCtx, root: &'a str, plan: &'a Plan, capture: Option<Capture<'a>>) -> Self {
        Self {
            job,
            plan,
            names: plan.reads_names().then(|| NameMatcher::new(&plan.query)),
            hits: HitList::new(plan.limit),
            counts: Counts::default(),
            reporter: Reporter::new(job, root, &plan.query),
            capture,
        }
    }

    /// Matches the names of a stored scan again.
    fn replay(mut self, candidates: Vec<Candidate>) -> Result<SearchResults> {
        self.report(true);

        // A replay runs inside the remote walk's async code too, so it only
        // checks for a cancel: matching stored names is quick.
        for candidate in candidates {
            self.job.check(None)?;

            if let Some(category) = self.admit(&candidate) {
                self.settle(&candidate, category, None);
            }

            self.tick();
        }

        Ok(self.finish())
    }

    /// Counts `candidate`, keeps it for the index, and returns its category
    /// when it passes the filters.
    pub(crate) fn admit(&mut self, candidate: &Candidate) -> Option<Category> {
        self.counts.scanned = self.counts.scanned.saturating_add(1);
        self.counts.current = Some(candidate.path.clone());

        if let Some(capture) = &mut self.capture {
            capture.keep(candidate);
        }

        let category = Category::of(&candidate.name, candidate.kind);
        self.plan
            .filter
            .admits(candidate, category)
            .then_some(category)
    }

    /// Matches `candidate`'s name and adds a hit if it or `line` matched.
    pub(crate) fn settle(
        &mut self,
        candidate: &Candidate,
        category: Category,
        line: Option<LineHit>,
    ) {
        let name = self.names.as_mut().and_then(|names| names.find(candidate));

        if let Some(hit) = Hit::new(candidate, category, name, line) {
            if self.hits.add(hit) {
                self.counts.matched = self.counts.matched.saturating_add(1);
            }
        }
    }

    /// Reports progress, if the last report is old enough.
    pub(crate) fn tick(&mut self) {
        self.report(false);
    }

    fn report(&mut self, force: bool) {
        let hits = &self.hits;
        self.reporter
            .report(&self.counts, force, false, || hits.top());
    }

    /// Stores the walk in the index if it was kept, sends the final results,
    /// and returns them.
    pub(crate) fn finish(mut self) -> SearchResults {
        if let Some(capture) = self.capture.take() {
            capture.store();
        }

        self.counts.current = None;
        let results = self.hits.top();
        self.reporter
            .report(&self.counts, true, true, || results.clone());

        SearchResults {
            results,
            scanned_entries: self.counts.scanned,
            matched_entries: self.counts.matched,
        }
    }
}
