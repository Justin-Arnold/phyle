//! Tests of fuzzy name matching.

use super::*;
use crate::search::category::{Category, Kind};
use crate::search::unified::Hit;

fn candidate(name: &str, relative: &str) -> Candidate {
    Candidate {
        name: name.to_string(),
        path: format!("/tmp/{name}"),
        parent: "/tmp".to_string(),
        kind: Kind::File,
        relative: relative.to_string(),
        size: None,
        modified: None,
    }
}

#[test]
fn match_indices_fall_within_the_file_name() {
    let candidate = candidate("CommandPalette.vue", "src/components/CommandPalette.vue");

    let name = NameMatcher::new("cp").find(&candidate);
    let hit =
        Hit::new(&candidate, Category::Code, name, None).expect("candidate should fuzzy match");

    assert_eq!(hit.name, "CommandPalette.vue");
    assert!(!hit.match_indices.is_empty());
    assert!(hit
        .match_indices
        .iter()
        .all(|index| *index < hit.name.chars().count()));
}

#[test]
fn fuzzy_matching_folds_accents_and_uses_smart_case() {
    let candidate = candidate("Café-Menü.txt", "Café-Menü.txt");
    let name_match = |query: &str| {
        NameMatcher::new(query)
            .find(&candidate)
            .map(|hit| (hit.indices, hit.score))
    };

    assert_eq!(
        name_match("cafe menu"),
        Some((vec![0, 1, 2, 3, 5, 6, 7, 8], 213))
    );
    assert_eq!(name_match("café"), Some((vec![0, 1, 2, 3], 109)));
    assert_eq!(name_match("Café"), Some((vec![0, 1, 2, 3], 109)));
    assert_eq!(name_match("menü"), Some((vec![5, 6, 7, 8], 104)));
    assert_eq!(
        name_match("cafe.txt"),
        Some((vec![0, 1, 2, 3, 9, 10, 11, 12], 198))
    );
    assert_eq!(name_match("CAFÉ"), None, "an uppercase query matches case");
    assert_eq!(name_match("CAFE"), None);
    assert_eq!(name_match("MENU"), None);
}
