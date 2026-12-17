//! Offline commands and native dialogs. No webview, jobs, saved connections
//! or keyring are needed to list, verify or restore a backup.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use gtk::{prelude::*, DialogFlags, MessageType, ResponseType as Response};

use super::{backups, Choice, Prompts, Sql};
use crate::db::location;
use crate::error::Result;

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

fn terminal(path: &Path) -> Sql<()> {
    let (copies, warnings) = backups::list(path);
    println!(
        "Database  {}\nBackups   {}",
        path.display(),
        backups::folder(path).display()
    );
    for warning in warnings {
        eprintln!("{warning}");
    }
    for (i, copy) in copies.iter().enumerate() {
        println!("{}  {}\n   {}", i + 1, copy.label(), copy.path.display());
    }
    if copies.is_empty() {
        println!("No migration backups found.");
    }
    Ok(())
}

/// Leave ordinary file arguments alone, including a folder named db.
/// A leading -- forces path handling even for a pair like db restore.
pub fn command(args: Vec<OsString>) -> Option<i32> {
    if args.len() < 2 || args[0] != "db" {
        return None;
    }
    let sub = args[1].to_str()?;
    if !matches!(sub, "backups" | "--help") {
        return None;
    }
    let result: Result<i32> = (|| {
        let path = location::store_file()?;
        let result = match sub {
            "backups" if args.len() == 2 => terminal(&path),
            _ => {
                println!("phyle db backups");
                return Ok(if sub == "--help" { 0 } else { 2 });
            }
        };
        result.map_err(|f| f.at(&path))?;
        Ok(0)
    })();
    Some(result.unwrap_or_else(|e| {
        eprintln!("phyle: {e}");
        1
    }))
}
