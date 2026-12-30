//! Tests of a search over a tree holding every kind and category, with and
//! without following symlinks.

use std::fs;
use std::path::Path;

use super::super::*;
use crate::search::category::{Category, Kind};
use crate::search::fixtures::{office_zip, opendocument, search, temp_root};

type Summary = (
    String,
    Kind,
    Category,
    MatchedBy,
    Option<u64>,
    Vec<usize>,
    Option<usize>,
    Option<String>,
    Option<usize>,
    Option<usize>,
    Option<usize>,
    i64,
);

fn summary(hit: &Hit) -> Summary {
    (
        hit.name.clone(),
        hit.kind,
        hit.category,
        hit.match_source,
        hit.size,
        hit.match_indices.clone(),
        hit.line_number,
        hit.line_text.clone(),
        hit.match_start,
        hit.match_end,
        hit.match_count,
        hit.score,
    )
}

/// A name-only hit's summary.
fn by_name(
    name: &str,
    kind: Kind,
    category: Category,
    size: Option<u64>,
    indices: Vec<usize>,
    score: i64,
) -> Summary {
    (
        name.to_string(),
        kind,
        category,
        MatchedBy::Name,
        size,
        indices,
        None,
        None,
        None,
        None,
        None,
        score,
    )
}

/// A tree with a name match, a content match, a combined match, a folder, an
/// archive, audio, an OpenDocument sheet, a symlink and a hidden file.
fn write_tree(root: &Path) {
    fs::write(root.join("notes.txt"), "alpha needle line\nsecond line\n").expect("notes");
    fs::write(root.join("needle-names.md"), "nothing here\n").expect("names");
    fs::write(
        root.join("both-needle.txt"),
        "a needle twice\nneedle again\n",
    )
    .expect("both");
    fs::create_dir_all(root.join("docs")).expect("docs");
    fs::write(
        root.join("docs").join("report.md"),
        "intro\nThe NEEDLE is here\n",
    )
    .expect("report");
    fs::create_dir_all(root.join("needle-dir")).expect("needle dir");
    fs::write(root.join("archive-needle.zip"), b"PK\x03\x04needle\0\0").expect("zip");
    fs::create_dir_all(root.join("media")).expect("media");
    fs::write(root.join("media").join("song-needle.mp3"), b"ID3\0needle\0").expect("song");
    fs::write(
        root.join("sheet-needle.ods"),
        office_zip(&[(
            "content.xml",
            &opendocument(
                "<office:spreadsheet><table:table><table:table-row><table:table-cell><text:p>needle in cell</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet>",
            ),
        )]),
    )
    .expect("ods");
    std::os::unix::fs::symlink("notes.txt", root.join("link-needle")).expect("symlink");
    fs::write(root.join(".hidden-needle.txt"), "needle").expect("hidden");
}

#[test]
fn a_tree_search_returns_every_kind_and_category_in_rank_order() {
    let root = temp_root("unified-tree");
    write_tree(&root);

    let results = search(
        &root,
        "needle",
        SearchOptions {
            match_scope: Scope::All,
            ..SearchOptions::default()
        },
    )
    .expect("run tree search");

    assert_eq!(
        results.results.iter().map(summary).collect::<Vec<_>>(),
        vec![
            (
                "both-needle.txt".to_string(),
                Kind::File,
                Category::Document,
                MatchedBy::Both,
                Some(28),
                vec![5, 6, 7, 8, 9, 10],
                Some(2),
                Some("needle again".to_string()),
                Some(0),
                Some(6),
                Some(2),
                1940,
            ),
            (
                "sheet-needle.ods".to_string(),
                Kind::File,
                Category::Spreadsheet,
                MatchedBy::Both,
                Some(618),
                vec![6, 7, 8, 9, 10, 11],
                Some(1),
                Some("needle in cell".to_string()),
                Some(0),
                Some(6),
                Some(1),
                1906,
            ),
            by_name(
                "needle-dir",
                Kind::Directory,
                Category::Directory,
                None,
                vec![0, 1, 2, 3, 4, 5],
                159,
            ),
            by_name(
                "needle-names.md",
                Kind::File,
                Category::Document,
                Some(13),
                vec![0, 1, 2, 3, 4, 5],
                159,
            ),
            by_name(
                "archive-needle.zip",
                Kind::File,
                Category::Archive,
                Some(12),
                vec![8, 9, 10, 11, 12, 13],
                152,
            ),
            by_name(
                "song-needle.mp3",
                Kind::File,
                Category::Audio,
                Some(11),
                vec![5, 6, 7, 8, 9, 10],
                152,
            ),
            by_name(
                "link-needle",
                Kind::Symlink,
                Category::File,
                None,
                vec![5, 6, 7, 8, 9, 10],
                152,
            ),
            (
                "report.md".to_string(),
                Kind::File,
                Category::Document,
                MatchedBy::Content,
                Some(25),
                vec![],
                Some(2),
                Some("The NEEDLE is here".to_string()),
                Some(4),
                Some(10),
                Some(1),
                1309,
            ),
            (
                "notes.txt".to_string(),
                Kind::File,
                Category::Document,
                MatchedBy::Content,
                Some(30),
                vec![],
                Some(1),
                Some("alpha needle line".to_string()),
                Some(6),
                Some(12),
                Some(1),
                1308,
            ),
        ]
    );
    assert_eq!(results.scanned_entries, 11);
    assert_eq!(results.matched_entries, 9);

    let report = results
        .results
        .iter()
        .find(|hit| hit.name == "report.md")
        .expect("report result");
    assert_eq!(
        report.path,
        root.join("docs").join("report.md").to_string_lossy()
    );
    assert_eq!(report.parent_path, root.join("docs").to_string_lossy());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn following_symlinks_reads_content_through_a_file_link() {
    let root = temp_root("unified-follow");
    write_tree(&root);

    let results = search(
        &root,
        "needle",
        SearchOptions {
            match_scope: Scope::All,
            follow_symlinks: true,
            ..SearchOptions::default()
        },
    )
    .expect("run tree search");

    let link = results
        .results
        .iter()
        .find(|hit| hit.name == "link-needle")
        .expect("link result");
    assert_eq!(
        summary(link),
        (
            "link-needle".to_string(),
            Kind::File,
            Category::File,
            MatchedBy::Both,
            Some(30),
            vec![5, 6, 7, 8, 9, 10],
            Some(1),
            Some("alpha needle line".to_string()),
            Some(6),
            Some(12),
            Some(1),
            1880,
        )
    );
    assert_eq!(results.scanned_entries, 11);
    assert_eq!(results.matched_entries, 9);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn file_identity_in_search_requires_the_whole_path_to_be_utf8() {
    use crate::backend::scratch::Scratch;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let root = Scratch::new("search-identity");
    let invalid = root.join(OsStr::from_bytes(b"dir-\xff"));
    fs::create_dir(&invalid).unwrap();
    fs::write(invalid.join("needle.txt"), b"wrong").unwrap();
    let find = || {
        search(&root, "needle", SearchOptions::default())
            .unwrap()
            .results
    };
    assert!(find().is_empty());
    fs::create_dir(root.join("dir-�")).unwrap();
    fs::write(root.join("dir-�/needle.txt"), b"found").unwrap();
    let hits = find();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, Scratch::text(&root.join("dir-�/needle.txt")));
}
