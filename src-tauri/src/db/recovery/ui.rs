//! Offline commands and native dialogs. No webview, jobs, saved connections
//! or keyring are needed to list, verify or restore a backup.
use std::path::PathBuf;

use gtk::{prelude::*, DialogFlags, MessageType, ResponseType as Response};

use super::{Choice, Prompts};

fn message(title: &str, body: &str, buttons: &[(&str, Response)]) -> Response {
    let dialog = gtk::MessageDialog::new(
        None::<&gtk::Window>,
        DialogFlags::MODAL,
        MessageType::Warning,
        gtk::ButtonsType::None,
        title,
    );
    dialog.set_title("Phyle — Database recovery");
    dialog.set_secondary_text(Some(body));
    dialog.add_buttons(buttons);
    dialog.set_default_response(Response::Cancel);
    let response = dialog.run();
    dialog.close();
    response
}

pub(in crate::db) const DESKTOP: Prompts = Prompts {
    fallback: |reason| {
        let body = format!(
            "{reason}\n\nReconnect the drive and retry, or save this backup in Phyle’s \
             local data folder. Your folder preference will stay the same."
        );
        match message(
            "Cannot save the migration backup",
            &body,
            &[
                ("Cancel", Response::Cancel),
                ("Use local backup this time", Response::Apply),
                ("Retry", Response::Yes),
            ],
        ) {
            Response::Yes => Choice::Retry,
            Response::Apply => Choice::Local,
            _ => Choice::Cancel,
        }
    },
};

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
