//! The GTK clipboard: offering files in every format other file managers
//! read, and reading them back in the first format that has them. Runs on
//! the main thread.

use gtk::{Clipboard, SelectionData, TargetEntry, TargetFlags};

use crate::error::{Error, ErrorKind, Result};

use super::{formats, ClipboardFiles, Mode};

/// The formats files are offered in, each with the info number GTK hands
/// back when an app asks for that format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    UriList,
    GnomeCopiedFiles,
    NautilusClipboard,
    KdeCutSelection,
    PlainText,
}

impl Format {
    const ALL: [Self; 5] = [
        Self::UriList,
        Self::GnomeCopiedFiles,
        Self::NautilusClipboard,
        Self::KdeCutSelection,
        Self::PlainText,
    ];

    fn target(self) -> &'static str {
        match self {
            Self::UriList => "text/uri-list",
            Self::GnomeCopiedFiles => "x-special/gnome-copied-files",
            Self::NautilusClipboard => "x-special/nautilus-clipboard",
            Self::KdeCutSelection => "application/x-kde-cutselection",
            Self::PlainText => "text/plain",
        }
    }

    fn info(self) -> u32 {
        match self {
            Self::UriList => 1,
            Self::GnomeCopiedFiles => 2,
            Self::NautilusClipboard => 3,
            Self::KdeCutSelection => 4,
            Self::PlainText => 5,
        }
    }

    fn from_info(info: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.info() == info)
    }

    fn entry(self) -> TargetEntry {
        TargetEntry::new(self.target(), TargetFlags::empty(), self.info())
    }

    fn atom(self) -> gdk::Atom {
        gdk::Atom::intern(self.target())
    }
}

/// The files' text in each format, kept for whenever an app asks.
struct Offer {
    uris: String,
    gnome: String,
    text: String,
}

impl Offer {
    fn fill(&self, data: &SelectionData, format: Format) {
        let bytes = match format {
            Format::UriList => self.uris.as_bytes(),
            Format::GnomeCopiedFiles | Format::NautilusClipboard => self.gnome.as_bytes(),
            Format::KdeCutSelection => "1".as_bytes(),
            Format::PlainText => {
                let _ = data.set_text(&self.text);
                return;
            }
        };

        data.set(&format.atom(), 8, bytes);
    }
}

/// Offers `paths` to copy or move. False when GTK wouldn't take them.
pub fn write(mode: Mode, paths: &[String]) -> Result<bool> {
    gtk_ready()?;

    let offer = Offer {
        uris: formats::uri_list(paths)?,
        gnome: formats::gnome_payload(mode, paths)?,
        text: paths.join("\n"),
    };
    let mut formats = vec![
        Format::UriList,
        Format::GnomeCopiedFiles,
        Format::NautilusClipboard,
        Format::PlainText,
    ];

    if mode == Mode::Move {
        formats.push(Format::KdeCutSelection);
    }

    let entries = formats.into_iter().map(Format::entry).collect::<Vec<_>>();
    let clipboard = Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    let taken = clipboard.set_with_data(&entries, move |_, data, info| {
        if let Some(format) = Format::from_info(info) {
            offer.fill(data, format);
        }
    });

    if taken {
        clipboard.store();
    }

    Ok(taken)
}

/// The files on the clipboard: from a GNOME or Nautilus payload, else from
/// a URI list, cut when KDE's flag says so.
pub fn read() -> Result<Option<ClipboardFiles>> {
    gtk_ready()?;

    let clipboard = Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    let text = |format: Format| {
        clipboard
            .wait_for_contents(&format.atom())
            .map(|data| text_of(&data))
    };

    for format in [Format::GnomeCopiedFiles, Format::NautilusClipboard] {
        if let Some(files) = text(format).and_then(|text| formats::read_gnome_payload(&text)) {
            return Ok(Some(files));
        }
    }

    let Some(uri_list) = text(Format::UriList) else {
        return Ok(None);
    };
    let paths = formats::read_uri_list(&uri_list);

    if paths.is_empty() {
        return Ok(None);
    }

    let cut = text(Format::KdeCutSelection).is_some_and(|flag| {
        let flag = flag.trim();
        flag == "1" || flag.eq_ignore_ascii_case("true")
    });

    Ok(Some(ClipboardFiles {
        mode: if cut { Mode::Move } else { Mode::Copy },
        paths,
    }))
}

fn gtk_ready() -> Result<()> {
    if gtk::is_initialized_main_thread() {
        return Ok(());
    }

    gtk::init().map_err(|error| {
        Error::new(
            ErrorKind::Clipboard,
            format!("Unable to initialize GTK clipboard access: {error}"),
        )
    })
}

/// Selection data as text, without trailing NULs.
fn text_of(data: &SelectionData) -> String {
    String::from_utf8_lossy(&data.data())
        .trim_end_matches('\0')
        .to_string()
}
