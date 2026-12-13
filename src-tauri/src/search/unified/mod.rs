//! One search over names and contents: the request as the UI sends it, the
//! [`Plan`] it is checked and prepared into, the [`Sweep`] every walk feeds,
//! and the results as the UI reads them.

mod filter;
mod hit;
mod merge;
mod options;
mod plan;
mod run;

pub use hit::{Hit, MatchedBy, SearchResults};
pub use options::{Scope, SearchOptions};
pub use run::run;

pub(crate) use plan::Plan;
pub(crate) use run::Sweep;

#[cfg(test)]
pub(crate) use plan::CONTENT_CAP;

#[cfg(test)]
mod tests;
