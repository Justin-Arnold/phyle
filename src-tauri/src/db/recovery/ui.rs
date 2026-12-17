//! Offline commands and native dialogs. No webview, jobs, saved connections
//! or keyring are needed to list, verify or restore a backup.
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use gtk::{prelude::*, DialogFlags, MessageType, ResponseType as Response};

use super::{backups, files, restore, Choice, Prompts, Sql};
use crate::db::{location, migrate};
use crate::error::{Error, ErrorKind, Result};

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
    downgrade: |detail| {
        message(
            "This downgrade will discard data",
            detail,
            &[("Cancel", Response::Cancel), ("Downgrade", Response::Yes)],
        ) == Response::Yes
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

const RESTORE_NOTICE: &str =
    "Changes since this backup will be absent. Transfers return as history only. \
    You may need to sign in again. Phyle will preserve the current database before replacing it.";

fn description(path: &Path, copy: &backups::Backup) -> String {
    format!(
        "{}\n\nRestore to {}\n\n{RESTORE_NOTICE}",
        copy.label(),
        path.display()
    )
}

fn graphical(path: &Path) -> i32 {
    loop {
        let (copies, warnings) = backups::list(path);
        let dialog = gtk::Dialog::with_buttons(
            Some("Phyle — Restore a backup"),
            None::<&gtk::Window>,
            DialogFlags::MODAL,
            &[
                ("Cancel", Response::Cancel),
                ("Browse…", Response::Apply),
                ("Review backup", Response::Accept),
            ],
        );
        dialog.set_default_size(560, 180);
        let area = dialog.content_area();
        area.set_border_width(20);
        area.set_spacing(12);
        let title = gtk::Label::new(Some("Choose a migration backup"));
        title.set_xalign(0.0);
        title.style_context().add_class("title");
        area.add(&title);
        let choices = gtk::ComboBoxText::new();
        for copy in &copies {
            choices.append_text(&copy.label());
        }
        if copies.is_empty() {
            area.add(&gtk::Label::new(Some(
                "No backups found. Browse to a saved Phyle backup.",
            )));
            dialog.set_response_sensitive(Response::Accept, false);
        } else {
            choices.set_active(Some(0));
            area.add(&choices);
        }
        let detail = gtk::Label::new(Some(&format!(
            "Database   {}\n{}",
            path.display(),
            warnings.join("\n")
        )));
        detail.set_xalign(0.0);
        detail.set_line_wrap(true);
        detail.set_max_width_chars(70);
        area.add(&detail);
        dialog.show_all();
        let response = dialog.run();
        let index = choices.active();
        dialog.close();
        let selected = match response {
            Response::Accept => index.map(|i| copies[i as usize].path.clone()),
            Response::Apply => choose(
                "Select a Phyle migration backup",
                gtk::FileChooserAction::Open,
            ),
            _ => return 0,
        };
        let Some(file) = selected else { continue };
        let result = restore::inspect(file).and_then(|copy| {
            if message(
                "Replace the current database?",
                &description(path, &copy),
                &[
                    ("Cancel", Response::Cancel),
                    ("Restore backup", Response::Yes),
                ],
            ) != Response::Yes
            {
                return Ok(None);
            }
            restore::install(path, &copy).map(Some)
        });
        match result {
            Ok(Some(kept)) => {
                message(
                    "Backup restored",
                    &format!(
                        "Reopen Phyle to continue. Previous files are in {}",
                        kept.display()
                    ),
                    &[("Close", Response::Close)],
                );
                return 0;
            }
            Ok(None) => continue,
            Err(f) => {
                message(
                    "Could not restore this backup",
                    &f.at(path).message,
                    &[("Close", Response::Close)],
                );
            }
        }
    }
}

pub fn opening_failed(error: Error) -> ! {
    if error.kind == ErrorKind::Cancelled {
        std::process::exit(0);
    }
    eprintln!("phyle: {error}");
    let Ok(path) = location::store_file() else {
        message(
            "Cannot open Phyle",
            &error.message,
            &[("Close", Response::Close)],
        );
        std::process::exit(1)
    };
    let current = files::read_only(&path)
        .and_then(|db| migrate::version(&db))
        .map(|v| format!("V{v}"))
        .unwrap_or_else(|_| "unreadable".into());
    let text = format!(
        "{error}\n\nDatabase {current}   ·   This build V{}\n{}\n\nBackups\n{}\n\n\
         Try reopening the last working version and quitting cleanly. \
         You can also restore a backup.",
        migrate::CURRENT,
        path.display(),
        backups::folder(&path).display(),
    );
    if message(
        "Phyle cannot open this database",
        &text,
        &[
            ("Quit", Response::Cancel),
            ("Open recovery…", Response::Yes),
        ],
    ) == Response::Yes
    {
        std::process::exit(graphical(&path));
    }
    std::process::exit(1)
}

fn answer(prompt: &str) -> String {
    eprint!("{prompt} ");
    let _ = io::stderr().flush();
    let mut reply = String::new();
    if io::stdin().read_line(&mut reply).is_err() {
        return String::new();
    }
    reply.trim().to_owned()
}

enum Action<'a> {
    List,
    Restore(Option<&'a OsString>),
}

fn terminal(path: &Path, action: Action<'_>) -> Sql<()> {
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
    let Action::Restore(argument) = action else {
        return Ok(());
    };
    let selection = argument.cloned().unwrap_or_else(|| {
        answer("Enter a backup number or path, or leave blank to cancel.").into()
    });
    if selection.is_empty() {
        return Ok(());
    }
    let file = match selection.to_str().and_then(|s| s.parse::<usize>().ok()) {
        Some(i) if i > 0 && i <= copies.len() => copies[i - 1].path.clone(),
        Some(_) => return super::fail("Choose a listed backup number."),
        None => PathBuf::from(selection),
    };
    let copy = restore::inspect(file)?;
    println!("\n{}", description(path, &copy));
    if answer("Type restore to continue.") != "restore" {
        println!("Restore cancelled.");
        return Ok(());
    }
    let kept = restore::install(path, &copy)?;
    println!(
        "Backup restored. Previous files are in {}. Reopen Phyle to continue.",
        kept.display()
    );
    Ok(())
}

/// Leave ordinary file arguments alone, including a folder named db.
/// A leading -- forces path handling even for a pair like db restore.
pub fn command(args: Vec<OsString>) -> Option<i32> {
    if args.len() < 2 || args[0] != "db" {
        return None;
    }
    let sub = args[1].to_str()?;
    if !matches!(sub, "backups" | "restore" | "recover" | "--help") {
        return None;
    }
    let result: Result<i32> = (|| {
        let path = location::store_file()?;
        let result = match sub {
            "backups" if args.len() == 2 => terminal(&path, Action::List),
            "restore" if args.len() <= 3 => terminal(&path, Action::Restore(args.get(2))),
            "recover" if args.len() == 2 => {
                gtk::init().map_err(|_| {
                    Error::new(
                        ErrorKind::Db,
                        "Cannot open the recovery window. Use phyle db restore in a terminal.",
                    )
                })?;
                return Ok(graphical(&path));
            }
            _ => {
                println!("phyle db backups\nphyle db restore [NUMBER|PATH]\nphyle db recover");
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
