//! Small app icons for the menu and chooser. Only GTK theme lookup needs
//! the main thread. Decode and encode images on a worker.

use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD, Engine};
use gtk::{gdk_pixbuf::Pixbuf, prelude::IconThemeExt, IconLookupFlags, IconTheme};
use tauri::AppHandle;

use super::desktop_entry::DesktopEntry;
use crate::jobs;

const SIZE: i32 = 40;

pub async fn for_app(app: AppHandle, id: String) -> Option<String> {
    let icon = DesktopEntry::by_id(&id)?.icon?;
    let path = if Path::new(&icon).is_absolute() {
        PathBuf::from(icon)
    } else {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let file = IconTheme::default()
                .and_then(|theme| theme.lookup_icon(&icon, SIZE, IconLookupFlags::empty()))
                .and_then(|info| info.filename());
            let _ = sender.send(file);
        })
        .ok()?;
        receiver.await.ok()??
    };

    jobs::blocking(move || Ok(png(&path))).await.ok().flatten()
}

fn png(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let image = Pixbuf::from_file_at_scale(path, SIZE, SIZE, true).ok()?;
    let bytes = image.save_to_bufferv("png", &[]).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_file_icon_is_encoded_as_a_small_png() {
        let url = png(Path::new("icons/32x32.png")).expect("bundled icon");
        assert!(url.starts_with("data:image/png;base64,iVBOR"));
    }

    #[test]
    fn a_missing_or_invalid_image_has_no_icon() {
        assert!(png(Path::new("does-not-exist.png")).is_none());
        assert!(png(Path::new("Cargo.toml")).is_none());
    }
}
