//! Tests of text extraction from Word, Excel, PowerPoint, OpenDocument and
//! PDF files.

use super::*;
use crate::search::fixtures::{office_zip, opendocument, pdf_with_text};

#[test]
fn word_text_keeps_entities_and_paragraph_breaks() {
    let bytes = office_zip(&[(
        "word/document.xml",
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:r><w:t>Quarterly &amp; budget</w:t></w:r></w:p>
            <w:p><w:r><w:t>Phyle roadmap</w:t></w:r></w:p>
            <w:p><w:r><w:t>R&amp;D planning</w:t></w:r></w:p>
          </w:body>
        </w:document>"#,
    )]);

    let text = Format::Word.text(&bytes).expect("extract docx text");

    assert!(text.contains("Quarterly & budget"), "{text:?}");
    assert!(text.contains("Phyle roadmap"), "{text:?}");
    assert!(text.contains("R&D planning"), "{text:?}");
    assert!(text.contains('\n'));
}

#[test]
fn excel_and_powerpoint_text_comes_from_their_text_parts() {
    let spreadsheet = office_zip(&[(
        "xl/sharedStrings.xml",
        r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>Budget forecast</t></si></sst>"#,
    )]);
    let presentation = office_zip(&[(
        "ppt/slides/slide1.xml",
        r#"<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Launch plan</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
    )]);

    let spreadsheet_text = Format::Excel.text(&spreadsheet).expect("extract xlsx text");
    let presentation_text = Format::PowerPoint
        .text(&presentation)
        .expect("extract pptx text");

    assert!(spreadsheet_text.contains("Budget forecast"));
    assert!(presentation_text.contains("Launch plan"));
}

#[test]
fn pdf_text_comes_from_its_pages() {
    let bytes = pdf_with_text("Phyle PDF Needle");
    let text = Format::Pdf.text(&bytes).expect("extract pdf text");

    assert!(text.contains("Phyle PDF Needle"));
}

#[test]
fn opendocument_text_comes_from_content_and_meta_parts_only_with_its_breaks_tabs_and_spaces() {
    let text_document = office_zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        (
            "content.xml",
            &opendocument(
                r#"<office:text><text:h>Title &amp; heading</text:h><text:p>First<text:line-break/>second</text:p><text:p>Tab<text:tab/>bed  spaced   words</text:p><text:p>Gap<text:s text:c="2"/>here<text:s/>and<text:s text:c="x"/>there</text:p></office:text>"#,
            ),
        ),
        (
            "styles.xml",
            r#"<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><text:p>Style text</text:p></office:document-styles>"#,
        ),
        (
            "meta.xml",
            r#"<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/"><office:meta><dc:title>Meta title</dc:title></office:meta></office:document-meta>"#,
        ),
    ]);
    let spreadsheet = office_zip(&[(
        "content.xml",
        &opendocument(
            "<office:spreadsheet><table:table><table:table-row><table:table-cell><text:p>A1</text:p></table:table-cell><table:table-cell><text:p>B1</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet>",
        ),
    )]);
    let presentation = office_zip(&[(
        "content.xml",
        &opendocument(
            "<office:presentation><draw:page><draw:frame><draw:text-box><text:p>Slide words</text:p></draw:text-box></draw:frame></draw:page></office:presentation>",
        ),
    )]);
    let as_extension =
        |bytes: &[u8], extension: &str| Format::of(extension).and_then(|format| format.text(bytes));

    assert_eq!(
        [
            as_extension(&text_document, "odt"),
            as_extension(&spreadsheet, "ods"),
            as_extension(&presentation, "odp"),
        ]
        .to_vec(),
        vec![
            Some(
                "Title & heading\nFirst\nsecond\nTab\tbed spaced words\nGap  here and there\nMeta title"
                    .to_string()
            ),
            Some("A1\nB1\n".to_string()),
            Some("Slide words\n".to_string()),
        ]
    );
    assert_eq!(
        as_extension(&text_document, "docx"),
        None,
        "the parts read depend on the extension"
    );
    assert_eq!(as_extension(b"not a zip", "odt"), None);
    assert_eq!(Format::of("odt"), Some(Format::OpenDocument));
    assert_eq!(Format::of("odg"), None);
    assert!(Format::of("ods").expect("ods").reads_part("content.xml"));
    assert!(Format::of("odp").expect("odp").reads_part("meta.xml"));
    assert!(!Format::of("odt").expect("odt").reads_part("styles.xml"));
    assert!(!Format::of("odt").expect("odt").reads_part("Content.xml"));
}
