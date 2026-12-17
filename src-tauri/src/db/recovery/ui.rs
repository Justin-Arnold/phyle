//! Offline commands and native dialogs. No webview, jobs, saved connections
//! or keyring are needed to list, verify or restore a backup.
use std::path::PathBuf;

use gtk::{prelude::*, ResponseType as Response};

fn choose(title: &str, kind: gtk::FileChooserAction) -> Option<PathBuf> {
    let chooser = gtk::FileChooserDialog::with_buttons(
        Some(title),
        None::<&gtk::Window>,
        kind,
        &[("Cancel", Response::Cancel), ("Choose", Response::Accept)],
    );
    chooser.set_local_only(true);
    let picked = if chooser.run() == Response::Accept {
        chooser.filename()
    } else {
        None
    };
    chooser.close();
    picked
}

pub fn select_folder() -> Option<String> {
    choose(
        "Choose a folder for migration backups",
        gtk::FileChooserAction::SelectFolder,
    )
    .and_then(|p| p.into_os_string().into_string().ok())
}
