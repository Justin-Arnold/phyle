use serde::Serialize;

use crate::error::{Error, ErrorKind};

/// The outcome of each item of a batch copy, move or delete, in input order.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BatchReport {
    pub items: Vec<ItemReport>,
    pub cancelled: bool,
}

impl BatchReport {
    pub fn new(mut items: Vec<ItemReport>, cancelled: bool) -> Self {
        items.sort_by_key(|item| item.index);
        Self { items, cancelled }
    }

    /// How many items failed, partway or before they changed anything.
    pub fn failed_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| matches!(item.status, ItemStatus::Failed | ItemStatus::Partial))
            .count()
    }

    /// True when the batch ran to the end and every item completed.
    pub fn all_done(&self) -> bool {
        !self.cancelled
            && self
                .items
                .iter()
                .all(|item| item.status == ItemStatus::Completed)
    }
}

/// What happened to one item of a batch. `affected` says whether the item's
/// source or destination may have changed, so a retry is not known to be safe.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ItemReport {
    pub index: usize,
    pub from: String,
    pub to: Option<String>,
    pub status: ItemStatus,
    pub affected: bool,
    pub errors: Vec<ItemError>,
}

impl ItemReport {
    /// An item the batch never reached.
    pub fn unstarted(index: usize, from: String, to: Option<String>) -> Self {
        Self {
            index,
            from,
            to,
            status: ItemStatus::NotStarted,
            affected: false,
            errors: Vec::new(),
        }
    }

    pub fn done(index: usize, from: String, to: Option<String>) -> Self {
        Self {
            index,
            from,
            to,
            status: ItemStatus::Completed,
            affected: true,
            errors: Vec::new(),
        }
    }

    /// A failed item: `Partial` when it was affected, `Failed` when not.
    pub fn error(
        index: usize,
        from: String,
        to: Option<String>,
        error: Error,
        affected: bool,
    ) -> Self {
        Self {
            index,
            from,
            to,
            status: if affected {
                ItemStatus::Partial
            } else {
                ItemStatus::Failed
            },
            affected,
            errors: vec![ItemError::from(error)],
        }
    }

    /// An item stopped part way by a cancel.
    pub fn stopped(
        index: usize,
        from: String,
        to: Option<String>,
        error: Error,
        affected: bool,
    ) -> Self {
        Self {
            index,
            from,
            to,
            status: ItemStatus::Cancelled,
            affected,
            errors: vec![ItemError::from(error)],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    Completed,
    Failed,
    Partial,
    Cancelled,
    NotStarted,
}

/// An [`Error`] recorded against one batch item.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ItemError {
    #[serde(rename = "code")]
    pub kind: ErrorKind,
    pub message: String,
    pub path: Option<String>,
}

impl From<Error> for ItemError {
    fn from(error: Error) -> Self {
        Self {
            kind: error.kind,
            message: error.message,
            path: error.path,
        }
    }
}
