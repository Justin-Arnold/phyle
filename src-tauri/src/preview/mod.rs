//! Previews: the start of a text file (`text`), a whole media file or a local
//! URL that streams it to the webview (`media`), and SHA-256 checksums
//! (`checksum`).

mod checksum;
mod media;
mod text;

pub use checksum::{checksum, checksum_pair, Checksum, ChecksumPair};
pub use media::{bytes, stream_url, MediaServer};
pub use text::{text, PreviewText};
