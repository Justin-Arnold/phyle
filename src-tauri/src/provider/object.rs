//! Object paths: how remotes and archives name their items, `/`-separated and
//! relative to the place's root.

use std::ffi::OsStr;

use crate::error::{Error, ErrorKind, Result};

/// `path` without its leading and trailing slashes. Spaces are kept, since a
/// name can begin or end with one.
pub fn clean(path: &str) -> String {
    path.trim_matches('/').to_string()
}

/// `path` as a folder: cleaned, with one trailing slash, or empty for the
/// root.
pub fn folder(path: &str) -> String {
    let path = clean(path);

    if path.is_empty() {
        path
    } else {
        format!("{path}/")
    }
}

/// The last component of `path`, or empty for the root.
pub fn leaf(path: &str) -> String {
    clean(path).rsplit('/').next().unwrap_or("").to_string()
}

/// The folder holding `path`, or `None` for the root.
pub fn parent(path: &str) -> Option<String> {
    let path = clean(path);

    if path.is_empty() {
        return None;
    }

    Some(
        path.rsplit_once('/')
            .map_or(String::new(), |(parent, _)| parent.to_string()),
    )
}

/// Whether two paths name the same item, slashes aside.
pub fn same(left: &str, right: &str) -> bool {
    left.trim_matches('/') == right.trim_matches('/')
}

/// The components of `path`, with `.` dropped and `..` taking one away.
pub fn components(path: &str) -> Vec<String> {
    let mut components = Vec::new();

    for component in clean(path).split('/') {
        match component {
            "" | "." => {}
            ".." => {
                components.pop();
            }
            component => components.push(component.to_string()),
        }
    }

    components
}

/// Whether `inner` lies strictly inside the folder `outer`.
pub fn is_inside(inner: &str, outer: &str) -> bool {
    let outer = components(outer);
    let inner = components(inner);
    inner.len() > outer.len() && inner.starts_with(&outer)
}

/// The child `name` of the folder `parent`.
pub fn child(parent: &str, name: &OsStr) -> Result<String> {
    let parent = clean(parent);
    let name = name.to_string_lossy();

    if name.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidPath,
            "Remote item names cannot be empty.",
        ));
    }

    if parent.is_empty() {
        Ok(name.into_owned())
    } else {
        Ok(format!("{parent}/{name}"))
    }
}

/// `child` joined under `parent` with one `/`, either side possibly empty.
pub fn join(parent: &str, child: &str) -> String {
    let parent = parent.trim_matches('/');
    let child = child.trim_matches('/');

    if parent.is_empty() {
        child.to_string()
    } else if child.is_empty() {
        parent.to_string()
    } else {
        format!("{parent}/{child}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_keeps_spaces_and_drops_only_slashes() {
        assert_eq!(clean("/ a b /"), " a b ");
        assert_eq!(clean("//x/y//"), "x/y");
        assert_eq!(folder(""), "");
        assert_eq!(folder("/x/y"), "x/y/");
        assert_eq!(leaf("x/y/ z"), " z");
        assert_eq!(leaf(""), "");
        assert!(same("x/y/", "/x/y"));
        assert!(!same("x/y ", "x/y"));
    }

    #[test]
    fn a_path_is_inside_a_folder_only_below_it() {
        assert!(is_inside("a/b/c", "a/b"));
        assert!(is_inside("a/b", ""));
        assert!(!is_inside("a/b", "a/b"));
        assert!(!is_inside("a/bc", "a/b"));
        assert!(is_inside("a/./b/../b/c", "a/b"));
    }

    #[test]
    fn children_and_joins_have_one_slash() {
        assert_eq!(child("", OsStr::new("x")).unwrap(), "x");
        assert_eq!(child("/a/", OsStr::new("x")).unwrap(), "a/x");
        assert_eq!(
            child("a", OsStr::new("")).unwrap_err().kind,
            ErrorKind::InvalidPath
        );
        assert_eq!(join("/a/", "/b/"), "a/b");
        assert_eq!(join("", "b"), "b");
        assert_eq!(join("a", ""), "a");
    }
}
