//! Tests of the hit list: one hit per path, and a cut hit coming back.

use super::*;
use crate::search::{Category, Kind};

fn hit(path: &str, match_source: MatchedBy, score: i64) -> Hit {
    Hit {
        name: path.trim_start_matches('/').to_string(),
        path: path.to_string(),
        parent_path: "/".to_string(),
        kind: Kind::File,
        category: Category::Document,
        size: None,
        modified_at: None,
        match_source,
        match_indices: Vec::new(),
        line_number: None,
        line_text: None,
        match_start: None,
        match_end: None,
        match_count: None,
        score,
    }
}

#[test]
fn a_path_whose_hit_was_cut_comes_back_when_it_matches_again() {
    let mut list = HitList::new(1);
    assert!(list.add(hit("/weak", MatchedBy::Name, 1)));
    for (index, path) in ["/b", "/c", "/d", "/e"].into_iter().enumerate() {
        assert!(list.add(hit(path, MatchedBy::Name, 10 + index as i64)));
    }
    assert!(
        list.hits.iter().all(|listed| listed.path != "/weak"),
        "the weak hit was cut"
    );

    assert!(
        !list.add(hit("/weak", MatchedBy::Both, 1000)),
        "not a new path"
    );

    assert_eq!(list.top()[0].path, "/weak");
}

#[test]
fn a_later_hit_for_a_listed_path_is_folded_into_it() {
    let mut list = HitList::new(5);
    assert!(list.add(hit("/a", MatchedBy::Name, 5)));
    assert!(!list.add(hit("/a", MatchedBy::Content, 7)));

    let top = list.top();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].match_source, MatchedBy::Both);
    assert_eq!(top[0].score, 12);
}
