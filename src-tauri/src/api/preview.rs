//! Commands for previews and checksums.

use specta::datatype::DataType;
use tauri::ipc::{InvokeResponseBody, IpcResponse, Response};
use tauri::State;

use crate::error::Result;
use crate::preview::{self, Checksum, ChecksumPair, MediaServer, PreviewText};
use crate::remote::Remotes;

/// A file's bytes, sent to the UI as an `ArrayBuffer` instead of JSON.
pub struct RawBytes(Vec<u8>);

impl IpcResponse for RawBytes {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Response::new(self.0).body()
    }
}

impl specta::Type for RawBytes {
    fn definition(_: &mut specta::Types) -> DataType {
        DataType::Reference(specta_typescript::define("ArrayBuffer"))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn preview_text(
    path: String,
    max_bytes: Option<usize>,
    remotes: State<'_, Remotes>,
) -> Result<PreviewText> {
    preview::text(&remotes, path, max_bytes).await
}

#[tauri::command]
#[specta::specta]
pub async fn preview_bytes(
    path: String,
    max_bytes: Option<u64>,
    remotes: State<'_, Remotes>,
) -> Result<RawBytes> {
    preview::bytes(&remotes, path, max_bytes)
        .await
        .map(RawBytes)
}

#[tauri::command]
#[specta::specta]
pub async fn preview_stream_url(
    path: String,
    media: State<'_, MediaServer>,
    remotes: State<'_, Remotes>,
) -> Result<String> {
    preview::stream_url(&media, &remotes, path).await
}

#[tauri::command]
#[specta::specta]
pub async fn checksum_compare(
    left_path: String,
    right_path: String,
    remotes: State<'_, Remotes>,
) -> Result<ChecksumPair> {
    preview::checksum_pair(&remotes, left_path, right_path).await
}

#[tauri::command]
#[specta::specta]
pub async fn checksum_file(path: String, remotes: State<'_, Remotes>) -> Result<Checksum> {
    preview::checksum(&remotes, path).await
}
