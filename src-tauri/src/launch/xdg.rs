//! Questions for `xdg-mime`: a file's MIME type, and the desktop's default
//! app for a MIME type.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// The MIME type xdg-mime gives the file at `path`.
pub fn mime_type_of(path: &Path) -> Option<String> {
    query(["filetype".as_ref(), path.as_os_str()])
}

/// The desktop file id of the default app for `mime_type`.
pub fn default_app_for(mime_type: &str) -> Option<String> {
    query(["default".as_ref(), OsStr::new(mime_type)])
}

/// `xdg-mime query …`: its trimmed answer, or `None` when it fails or has
/// nothing to say.
fn query(args: [&OsStr; 2]) -> Option<String> {
    let output = Command::new("xdg-mime")
        .arg("query")
        .args(args)
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout)
        .ok()
        .map(|answer| answer.trim().to_string())
        .filter(|answer| !answer.is_empty())
}
