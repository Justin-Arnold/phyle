mod pack;
mod parse;
mod runner;
mod runner_cancel;
mod script;

/// Each field followed by a NUL, the way `find -printf` and `stat -c` print
/// them.
fn record(fields: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for field in fields {
        bytes.extend_from_slice(field.as_bytes());
        bytes.push(0);
    }
    bytes
}
