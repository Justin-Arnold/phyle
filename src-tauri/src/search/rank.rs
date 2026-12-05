//! How a content match is scored, and the order hits are listed in.

use std::cmp::Ordering;

use super::text::Needle;
use super::unified::Hit;

const LINE_BASE: i64 = 1_000;
const NEAR_TOP: i64 = 160;
const NEAR_START: i64 = 120;
const AT_INDENT: i64 = 20;
const IN_NAME: i64 = 420;
const IN_FOLDER: i64 = 120;
const PER_REPEAT: i64 = 35;
const COUNTED_REPEATS: usize = 24;

/// The score of a match at byte `start` of line `number`: 1,000, plus up to
/// 160 for a line near the top of the file, up to 120 for a match near the
/// start of the line, and 20 for a match at its first non-blank character.
pub(crate) fn line_score(number: usize, line: &str, start: usize) -> i64 {
    let mut score = LINE_BASE + headroom(number, NEAR_TOP) + headroom(start, NEAR_START);

    if line
        .char_indices()
        .find(|(_, character)| !character.is_whitespace())
        .is_some_and(|(index, _)| index == start)
    {
        score += AT_INDENT;
    }

    score
}

/// What a file earns for holding a literal query in its name (420) or its
/// folder (120), ASCII case ignored. A regex earns nothing here.
pub(crate) fn path_bonus(needle: &Needle, name: &str, folder: &str) -> i64 {
    let Needle::Literal { text, .. } = needle else {
        return 0;
    };
    let query = text.to_ascii_lowercase();
    let mut bonus = 0;

    if name.to_ascii_lowercase().contains(&query) {
        bonus += IN_NAME;
    }

    if folder.to_ascii_lowercase().contains(&query) {
        bonus += IN_FOLDER;
    }

    bonus
}

/// What `count` matching lines earn together: 35 each, counting up to 24.
pub(crate) fn repeat_bonus(count: usize) -> i64 {
    i64::try_from(count.min(COUNTED_REPEATS)).unwrap_or(0) * PER_REPEAT
}

/// Hits matched by both name and content first, then by name, then by
/// content; within each, by score, kind, name (case ignored) and path.
pub(crate) fn by_rank(a: &Hit, b: &Hit) -> Ordering {
    b.match_source
        .cmp(&a.match_source)
        .then_with(|| b.score.cmp(&a.score))
        .then_with(|| a.kind.cmp(&b.kind))
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.path.cmp(&b.path))
}

/// How much of `span` is left after `value`: `span` at zero, none from
/// `span` on.
fn headroom(value: usize, span: i64) -> i64 {
    span - i64::try_from(value).unwrap_or(i64::MAX).min(span)
}
