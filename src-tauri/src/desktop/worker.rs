//! A background thread fed through a channel: started on first use, and
//! started again when the one before has stopped.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;

use crate::error::{Error, ErrorKind, Result};

/// The sending end of a worker thread's channel, once the worker runs.
pub struct LazyWorker<C> {
    sender: Mutex<Option<Sender<C>>>,
}

impl<C> Default for LazyWorker<C> {
    fn default() -> Self {
        Self {
            sender: Mutex::new(None),
        }
    }
}

impl<C: Send + 'static> LazyWorker<C> {
    /// Hands `command` to the worker. When none runs, `start` gets a new
    /// channel and must spawn the thread that drains its receiver. A worker
    /// found stopped is started again, once.
    ///
    /// Errors are [`ErrorKind::Watch`], worded "{unavailable}: …" when the
    /// worker can't be reached or started and "{unavailable}." when no
    /// worker took the command.
    pub fn send(
        &self,
        command: C,
        unavailable: &str,
        mut start: impl FnMut(Sender<C>, Receiver<C>) -> Result<()>,
    ) -> Result<()> {
        let mut command = command;

        for _ in 0..2 {
            match self.sender(unavailable, &mut start)?.send(command) {
                Ok(()) => return Ok(()),
                Err(returned) => command = returned.0,
            }

            if let Ok(mut sender) = self.sender.lock() {
                *sender = None;
            }
        }

        Err(Error::new(ErrorKind::Watch, format!("{unavailable}.")))
    }

    /// Hands `command` to the worker if one runs; otherwise drops it, since
    /// there's nothing for it to change.
    pub fn send_if_running(&self, command: C) {
        if let Ok(stored) = self.sender.lock() {
            if let Some(sender) = stored.as_ref() {
                let _ = sender.send(command);
            }
        }
    }

    /// The running worker's sender, starting the worker if there is none.
    fn sender(
        &self,
        unavailable: &str,
        start: &mut impl FnMut(Sender<C>, Receiver<C>) -> Result<()>,
    ) -> Result<Sender<C>> {
        let mut stored = self
            .sender
            .lock()
            .map_err(|error| Error::new(ErrorKind::Watch, format!("{unavailable}: {error}")))?;

        if let Some(sender) = stored.as_ref() {
            return Ok(sender.clone());
        }

        let (sender, receiver) = mpsc::channel();
        start(sender.clone(), receiver)?;
        *stored = Some(sender.clone());
        Ok(sender)
    }
}

#[cfg(test)]
mod tests;
