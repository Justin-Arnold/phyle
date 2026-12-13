//! The listing's pace, its stall limit and stopping, in paused time.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures::stream;

use super::*;
use crate::backend::scratch::Scratch;
use crate::model::EntryKind;

fn entry(name: &str) -> Entry {
    Entry {
        name: name.to_string(),
        path: format!("/folder/{name}"),
        kind: EntryKind::File,
        size: Some(0),
        modified_at: None,
        is_hidden: false,
        is_symlink: false,
        is_readonly: false,
        tag_color: None,
        error: None,
    }
}

fn names(batch: &[Entry]) -> Vec<&str> {
    batch.iter().map(|entry| entry.name.as_str()).collect()
}

/// A listing that never ends.
fn forever() -> Listing<'static> {
    stream::pending().boxed()
}

/// What `pace` sent, with how long after the start each batch went.
async fn paced(listing: Listing<'static>) -> (Vec<(Duration, Vec<Entry>)>, Result<()>) {
    let start = Instant::now();
    let mut sent = Vec::new();
    let result = pace(async { Ok(listing) }, "/folder", |batch| {
        sent.push((start.elapsed(), batch));
        Ok(())
    })
    .await;
    (sent, result)
}

#[tokio::test(start_paused = true)]
async fn a_folder_read_quickly_comes_as_one_batch() {
    let listing = stream::iter([
        Ok(vec![entry("a"), entry("b")]),
        Ok(vec![entry("c")]),
        Ok(vec![]),
    ])
    .boxed();

    let (sent, result) = paced(listing).await;
    result.expect("the listing finishes");
    assert_eq!(sent.len(), 1);
    assert_eq!(names(&sent[0].1), ["a", "b", "c"]);
}

#[tokio::test(start_paused = true)]
async fn what_has_come_is_sent_while_the_rest_is_awaited() {
    let listing = stream::iter([Ok(vec![entry("a")])])
        .chain(forever())
        .boxed();

    let (sent, result) = paced(listing).await;
    assert_eq!(
        sent.len(),
        1,
        "the item went out at the flush, not at the end"
    );
    assert_eq!(sent[0].0, FLUSH_EVERY);
    assert_eq!(names(&sent[0].1), ["a"]);

    let error = result.expect_err("a folder that goes quiet times out");
    assert_eq!(error.kind, ErrorKind::TimedOut);
    assert_eq!(error.path.as_deref(), Some("/folder"));
    assert_eq!(error.message, "The folder didn't answer for 30 seconds.");
}

#[tokio::test(start_paused = true)]
async fn a_full_batch_goes_at_once_and_a_big_one_in_pieces() {
    let many: Vec<Entry> = (0..MOST_PER_BATCH * 2 + 5_000)
        .map(|number| entry(&number.to_string()))
        .collect();
    let listing = stream::iter([Ok(many)]).chain(forever()).boxed();

    let (sent, result) = paced(listing).await;
    assert_eq!(result.expect_err("goes quiet").kind, ErrorKind::TimedOut);
    let sizes: Vec<(Duration, usize)> = sent.iter().map(|(at, batch)| (*at, batch.len())).collect();
    assert_eq!(
        sizes,
        [
            (Duration::ZERO, MOST_PER_BATCH),
            (Duration::ZERO, MOST_PER_BATCH),
            (FLUSH_EVERY, 5_000),
        ],
        "full batches go without waiting; the rest at the flush"
    );
}

#[tokio::test(start_paused = true)]
async fn a_trickle_is_sent_at_most_every_flush() {
    let listing = stream::unfold(0, |count| async move {
        if count == 10 {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
        Some((Ok(vec![entry(&count.to_string())]), count + 1))
    })
    .boxed();

    let (sent, result) = paced(listing).await;
    result.expect("the listing finishes");
    let total: usize = sent.iter().map(|(_, batch)| batch.len()).sum();
    assert_eq!(total, 10);
    assert!(sent.len() < 10, "items are gathered, not sent one by one");
    for pair in sent.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= FLUSH_EVERY, "{:?}", pair[1].0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_folder_that_never_answers_times_out() {
    let start = Instant::now();
    let opening = futures::future::pending::<Result<Listing<'static>>>();
    let error = pace(opening, "/folder", |_| Ok(()))
        .await
        .expect_err("a listing that never opens times out");
    assert_eq!(error.kind, ErrorKind::TimedOut);
    assert_eq!(start.elapsed(), STALL);

    let start = Instant::now();
    let (sent, result) = paced(forever()).await;
    assert!(sent.is_empty());
    assert_eq!(result.expect_err("times out").kind, ErrorKind::TimedOut);
    assert_eq!(start.elapsed(), STALL);
}

#[tokio::test(start_paused = true)]
async fn entries_before_an_error_are_sent_before_it() {
    let listing = stream::iter([
        Ok(vec![entry("a")]),
        Err(Error::new(ErrorKind::RemoteFailed, "The server went away.")),
        Ok(vec![entry("b")]),
    ])
    .boxed();

    let (sent, result) = paced(listing).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(names(&sent[0].1), ["a"]);
    assert_eq!(result.expect_err("fails").kind, ErrorKind::RemoteFailed);
}

#[tokio::test(start_paused = true)]
async fn a_failed_send_ends_the_listing() {
    let listing = stream::iter([Ok(vec![entry("a")])]).boxed();
    let error = pace(async { Ok(listing) }, "/folder", |_| {
        Err(Error::new(ErrorKind::Io, "The window is gone."))
    })
    .await
    .expect_err("fails");
    assert_eq!(error.message, "The window is gone.");
}

/// Sets its flag when dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(start_paused = true)]
async fn stopping_a_listing_drops_what_it_was_reading() {
    let listings = Listings::default();
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = Dropped(dropped.clone());
    let listing = stream::pending::<Result<Vec<Entry>>>()
        .map(move |item| {
            let _ = &guard;
            item
        })
        .boxed();

    let (running, registration) = listings.start("list-1").expect("starts");
    assert!(listings.is_running("list-1"));
    let reading = Abortable::new(paced(listing), registration);
    let stop = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        listings.stop("list-1");
    };
    let (read, ()) = futures::join!(reading, stop);
    assert!(read.is_err(), "the listing was stopped");
    assert!(dropped.load(Ordering::SeqCst), "the stream went with it");
    assert!(!listings.is_running("list-1"));
    drop(running);
}

#[test]
fn a_stop_before_the_start_still_counts() {
    let listings = Listings::default();
    listings.stop("list-1");
    assert!(listings.start("list-1").is_none());
    assert_eq!(listings.early_stops(), 0, "the stop is used up");
    assert!(listings.start("list-1").is_some(), "only once");
}

#[test]
fn early_stops_are_bounded() {
    let listings = Listings::default();
    for number in 0..EARLY_STOPS + 10 {
        listings.stop(&format!("list-{number}"));
    }
    assert_eq!(listings.early_stops(), EARLY_STOPS);
    assert!(listings.start("list-0").is_some(), "the oldest was dropped");
    assert!(listings
        .start(&format!("list-{}", EARLY_STOPS + 9))
        .is_none());
}

#[test]
fn a_finished_listing_leaves_the_list_and_a_newer_one_stays() {
    let listings = Listings::default();
    let (older, _) = listings.start("list-1").expect("starts");
    let (newer, _) = listings.start("list-1").expect("starts again");
    drop(older);
    assert!(
        listings.is_running("list-1"),
        "the newer one is still running"
    );
    drop(newer);
    assert!(!listings.is_running("list-1"));
}

#[tokio::test]
async fn serving_a_folder_sends_its_entries_then_done() {
    let root = Scratch::new("listing-serve");
    for number in 0..600 {
        fs::write(root.join(format!("{number}.txt")), "").expect("write a file");
    }
    let remotes = Remotes::default();
    let listings = Listings::default();

    let mut sent = Vec::new();
    serve(
        &remotes,
        &listings,
        root.to_string_lossy().into_owned(),
        None,
        "list-1",
        |entries, done| {
            sent.push((entries, done));
            Ok(())
        },
    )
    .await
    .expect("lists the folder");

    let (last, rest) = sent.split_last().expect("something was sent");
    assert!(
        last.0.is_empty() && last.1,
        "the last message is an empty done"
    );
    assert!(rest.iter().all(|(_, done)| !done));
    let total: usize = rest.iter().map(|(entries, _)| entries.len()).sum();
    assert_eq!(total, 600);
    assert!(!listings.is_running("list-1"));
}

#[tokio::test]
async fn serving_a_listing_stopped_before_it_began_fails_as_cancelled() {
    let remotes = Remotes::default();
    let listings = Listings::default();
    listings.stop("list-1");

    let error = serve(
        &remotes,
        &listings,
        "/".to_string(),
        None,
        "list-1",
        |_, _| panic!("nothing is sent"),
    )
    .await
    .expect_err("fails");
    assert_eq!(error.kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn serving_a_file_fails_as_not_a_folder() {
    let root = Scratch::new("listing-not-a-folder");
    let file = root.join("note.txt");
    fs::write(&file, "").expect("write a file");
    let remotes = Remotes::default();
    let listings = Listings::default();

    let error = serve(
        &remotes,
        &listings,
        file.to_string_lossy().into_owned(),
        None,
        "list-1",
        |_, _| panic!("nothing is sent"),
    )
    .await
    .expect_err("fails");
    assert_eq!(error.kind, ErrorKind::NotAFolder);
}
