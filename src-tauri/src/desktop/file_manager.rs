//! Phyle as the desktop's file manager on D-Bus, `org.freedesktop.FileManager1`,
//! which browsers and other apps call to show a download or a file in its
//! folder. Only the Phyle that owns the store answers. When another app has
//! the name, Phyle waits in the bus's queue and has it once that app lets it
//! go. When Phyle isn't running, its D-Bus service file starts it to answer.

use std::path::Path;

use tauri::{AppHandle, Manager};
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use super::shows::{self, Show};

/// The name Phyle takes on the session bus.
pub const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";

/// The bus connection, kept while Phyle runs so the name stays Phyle's.
pub struct Bus(#[allow(dead_code)] zbus::blocking::Connection);

struct FileManager {
    app: AppHandle,
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl FileManager {
    /// Shows each folder itself.
    fn show_folders(&self, uris: Vec<String>, startup_id: String) {
        self.show(&uris, startup_id, Show::folder);
    }

    /// Shows each item in its folder, with the cursor on it.
    fn show_items(&self, uris: Vec<String>, startup_id: String) {
        self.show(&uris, startup_id, Show::item);
    }

    /// Phyle has no properties window, so each item is shown in its folder.
    fn show_item_properties(&self, uris: Vec<String>, startup_id: String) {
        self.show(&uris, startup_id, Show::item);
    }
}

impl FileManager {
    fn show(&self, uris: &[String], startup_id: String, each: fn(&Path) -> Option<Show>) {
        let token =
            Some(startup_id).filter(|id| !id.is_empty() && !id.contains(char::is_whitespace));
        shows::deliver(&self.app, shows_of(uris, each), token);
    }
}

/// What showing `uris` asks, each a `file://` URI or an absolute path. Any
/// other kind is left out.
fn shows_of(uris: &[String], each: fn(&Path) -> Option<Show>) -> Vec<Show> {
    uris.iter()
        .filter(|uri| uri.starts_with('/') || uri.contains("://"))
        .filter_map(|uri| shows::path_of(uri.as_ref(), Path::new("/")))
        .filter_map(|path| each(&path))
        .collect()
}

/// Asks for the name on the session bus and answers it, from a thread of
/// its own. Another app may take the name over later. With no session bus,
/// Phyle goes on without it.
pub fn serve(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("phyle-dbus".into())
        .spawn(move || {
            let asked = zbus::blocking::connection::Builder::session()
                .and_then(|builder| builder.serve_at(PATH, FileManager { app: app.clone() }))
                .and_then(|builder| builder.build())
                .and_then(|connection| {
                    let reply = connection
                        .request_name_with_flags(NAME, RequestNameFlags::AllowReplacement.into())?;
                    Ok((connection, reply))
                });
            match asked {
                Ok((connection, reply)) => {
                    if reply == RequestNameReply::InQueue {
                        eprintln!("phyle: another app has {NAME}, so Phyle waits its turn");
                    }
                    app.manage(Bus(connection));
                }
                Err(error) => eprintln!("phyle: not answering {NAME} on D-Bus: {error}"),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(folder: &str, item: Option<&str>) -> Show {
        Show {
            folder: folder.into(),
            item: item.map(Into::into),
        }
    }

    #[test]
    fn file_uris_and_absolute_paths_are_shown_and_others_left_out() {
        let uris = [
            "file:///home/someone/Downloads/report%201.pdf",
            "/srv/media/films",
            "sftp://agents/home/someone",
            "relative/path",
        ]
        .map(String::from);

        assert_eq!(
            shows_of(&uris, Show::item),
            [
                show(
                    "/home/someone/Downloads",
                    Some("/home/someone/Downloads/report 1.pdf")
                ),
                show("/srv/media", Some("/srv/media/films")),
            ]
        );
        assert_eq!(
            shows_of(&uris, Show::folder),
            [
                show("/home/someone/Downloads/report 1.pdf", None),
                show("/srv/media/films", None),
            ]
        );
    }
}
