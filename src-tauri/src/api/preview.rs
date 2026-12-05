//! Commands for previews and checksums.

use tauri::ipc::Response;
use tauri::State;

use crate::error::Result;
use crate::preview::{self, Checksum, ChecksumPair, MediaServer, PreviewText};
use crate::remote::Remotes;

#[tauri::command]
pub async fn preview_text(
    path: String,
    max_bytes: Option<usize>,
    remotes: State<'_, Remotes>,
) -> Result<PreviewText> {
    preview::text(&remotes, path, max_bytes).await
}

#[tauri::command]
pub async fn preview_bytes(
    path: String,
    max_bytes: Option<u64>,
    remotes: State<'_, Remotes>,
) -> Result<Response> {
    preview::bytes(&remotes, path, max_bytes)
        .await
        .map(Response::new)
}

#[tauri::command]
pub async fn preview_stream_url(
    path: String,
    media: State<'_, MediaServer>,
    remotes: State<'_, Remotes>,
) -> Result<String> {
    preview::stream_url(&media, &remotes, path).await
}

#[tauri::command]
pub async fn checksum_compare(
    left_path: String,
    right_path: String,
    remotes: State<'_, Remotes>,
) -> Result<ChecksumPair> {
    preview::checksum_pair(&remotes, left_path, right_path).await
}

#[tauri::command]
pub async fn checksum_file(path: String, remotes: State<'_, Remotes>) -> Result<Checksum> {
    preview::checksum(&remotes, path).await
}
