//! Fixtures for the search tests: temporary roots, Office and PDF bytes, and
//! a local search run without an app.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::jobs::{JobCtx, Jobs};
use crate::paths;

use super::index::NameIndex;
use super::unified::{Plan, SearchOptions, SearchResults};
use super::walk::search_local;

/// A fresh, empty folder under the temp dir.
pub(crate) fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-search-{label}-{}", paths::nonce(10)));
    fs::create_dir_all(&root).expect("create search root");
    root
}

/// Searches the local folder `root` with a fresh index.
pub(crate) fn search(root: &Path, query: &str, options: SearchOptions) -> Result<SearchResults> {
    search_with(root, query, options, &NameIndex::default())
}

/// Searches the local folder `root` with `index`.
pub(crate) fn search_with(
    root: &Path,
    query: &str,
    options: SearchOptions,
    index: &NameIndex,
) -> Result<SearchResults> {
    let plan = Plan::new(options, query)?;
    search_local(
        &JobCtx::detached(Jobs::default(), None),
        index,
        root.to_str().unwrap(),
        &plan,
    )
}

/// Searches the opened remote folder `start`, written `root`, with a fresh
/// index.
pub(crate) fn search_remote_at(
    start: &crate::provider::At<'_>,
    root: &str,
    query: &str,
    options: SearchOptions,
) -> Result<SearchResults> {
    let plan = Plan::new(options, query)?;
    let job = JobCtx::detached(Jobs::default(), None);
    tauri::async_runtime::block_on(super::walk::search_at(&job, root, start, &plan))
}

/// A stored zip of `parts`, each a name and its text.
pub(crate) fn office_zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);

    for (name, content) in parts {
        writer.start_file(*name, options).expect("start zip file");
        writer
            .write_all(content.as_bytes())
            .expect("write zip file");
    }

    writer.finish().expect("finish zip").into_inner()
}

/// An OpenDocument `content.xml` with `body` inside its body.
pub(crate) fn opendocument(body: &str) -> String {
    format!(
        r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"><office:body>{body}</office:body></office:document-content>"#
    )
}

/// A one-page PDF showing `text` in Helvetica.
pub(crate) fn pdf_with_text(text: &str) -> Vec<u8> {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)");
    let stream = format!("BT /F1 12 Tf 72 720 Td ({escaped}) Tj ET\n");
    let objects = [
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n".to_string(),
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
            stream.len(),
            stream
        ),
        "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();

    for object in objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(object.as_bytes());
    }

    let xref_start = pdf.len();
    write!(
        &mut pdf,
        "xref\n0 {}\n0000000000 65535 f \n",
        offsets.len() + 1
    )
    .expect("write xref header");

    for offset in &offsets {
        writeln!(&mut pdf, "{offset:010} 00000 n ").expect("write xref entry");
    }

    write!(
        &mut pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n",
        offsets.len() + 1
    )
    .expect("write trailer");

    pdf
}
