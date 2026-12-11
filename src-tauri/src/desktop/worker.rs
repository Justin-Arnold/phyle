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
        // Held while sending, so a worker that retires (see `retire`) either
        // gets the command or is already forgotten.
        let mut stored = self
            .sender
            .lock()
            .map_err(|error| Error::new(ErrorKind::Watch, format!("{unavailable}: {error}")))?;
        let mut command = command;

        for _ in 0..2 {
            if stored.is_none() {
                let (sender, receiver) = mpsc::channel();
                start(sender.clone(), receiver)?;
                *stored = Some(sender);
            }

            match stored.as_ref().map(|sender| sender.send(command)) {
                Some(Ok(())) => return Ok(()),
                Some(Err(returned)) => command = returned.0,
                None => break,
            }

            *stored = None;
        }

        Err(Error::new(ErrorKind::Watch, format!("{unavailable}.")))
    }

    /// For a worker with nothing left to do: the next command if one has
    /// arrived, or else `None`, with the worker forgotten so the next send
    /// starts another. A worker given `None` must return.
    pub fn retire(&self, receiver: &Receiver<C>) -> Option<C> {
        let mut stored = self.sender.lock().ok()?;
        match receiver.try_recv() {
            Ok(command) => Some(command),
            Err(_) => {
                *stored = None;
                None
            }
        }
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
}

#[cfg(test)]
mod tests;
