//! Tests for starting, reusing and restarting a lazy worker.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Starts a worker that echoes each command back on `echo`, so a test can
/// see which commands arrived.
fn echoing(
    starts: &AtomicUsize,
    echo: Sender<u32>,
) -> impl FnMut(Sender<u32>, Receiver<u32>) -> Result<()> + '_ {
    move |_, receiver| {
        starts.fetch_add(1, Ordering::SeqCst);
        let echo = echo.clone();
        thread::spawn(move || {
            for command in receiver {
                let _ = echo.send(command);
            }
        });
        Ok(())
    }
}

#[test]
fn the_worker_starts_on_first_use_and_is_reused() {
    let worker = LazyWorker::default();
    let starts = AtomicUsize::new(0);
    let (echo, echoed) = mpsc::channel();

    worker
        .send(1, "Unavailable", echoing(&starts, echo.clone()))
        .expect("send");
    worker
        .send(2, "Unavailable", echoing(&starts, echo))
        .expect("send");

    assert_eq!(echoed.recv().expect("first"), 1);
    assert_eq!(echoed.recv().expect("second"), 2);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
}

#[test]
fn a_stopped_worker_is_started_again() {
    let worker = LazyWorker::default();
    let starts = AtomicUsize::new(0);
    let (echo, echoed) = mpsc::channel();

    worker
        .send(1, "Unavailable", |_, receiver| {
            starts.fetch_add(1, Ordering::SeqCst);
            drop(receiver);
            Ok(())
        })
        .expect_err("the first worker stops at once, and so does its restart");
    assert_eq!(starts.load(Ordering::SeqCst), 2);

    worker
        .send(3, "Unavailable", echoing(&starts, echo))
        .expect("send");
    assert_eq!(echoed.recv().expect("echoed"), 3);
    assert_eq!(starts.load(Ordering::SeqCst), 3);
}

#[test]
fn a_worker_that_never_takes_the_command_is_reported_unavailable() {
    let worker = LazyWorker::default();

    let error = worker
        .send(1, "Directory watching is unavailable", |_, receiver| {
            drop(receiver);
            Ok(())
        })
        .expect_err("no worker");

    assert_eq!(error.kind, ErrorKind::Watch);
    assert_eq!(error.message, "Directory watching is unavailable.");
}

#[test]
fn a_worker_that_cannot_start_passes_its_error_on() {
    let worker = LazyWorker::<u32>::default();

    let error = worker
        .send(1, "Unavailable", |_, _| {
            Err(Error::new(ErrorKind::Watch, "Unavailable: no watcher"))
        })
        .expect_err("start failed");

    assert_eq!(error.message, "Unavailable: no watcher");
}

#[test]
fn a_worker_that_retires_when_idle_loses_no_command() {
    let worker = std::sync::Arc::new(LazyWorker::<u32>::default());
    let starts = std::sync::Arc::new(AtomicUsize::new(0));
    let (echo, echoed) = mpsc::channel();

    for command in 0..500 {
        let shared = worker.clone();
        let starts = starts.clone();
        let echo = echo.clone();
        worker
            .send(command, "Unavailable", move |_, receiver| {
                starts.fetch_add(1, Ordering::SeqCst);
                let shared = shared.clone();
                let echo = echo.clone();
                thread::spawn(move || {
                    let mut next = receiver.recv().ok();
                    while let Some(command) = next {
                        let _ = echo.send(command);
                        next = shared.retire(&receiver);
                    }
                });
                Ok(())
            })
            .expect("send");
    }

    let mut got = (0..500)
        .map(|_| {
            echoed
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("every command arrives")
        })
        .collect::<Vec<_>>();
    got.sort_unstable();
    assert_eq!(got, (0..500).collect::<Vec<_>>());
    assert!(starts.load(Ordering::SeqCst) >= 1);
}
