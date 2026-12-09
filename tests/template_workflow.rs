use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

use roxmltree::Document as Xml;
use zip::ZipArchive;

const MINUTES: &[u8] = include_bytes!("fixtures/minutes-template.docx");
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut entry = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn text(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.has_tag_name((W, "t")))
        .filter_map(|n| n.text())
        .collect()
}

#[test]
fn opening_and_saving_an_independent_document_preserves_every_part() -> cmi_docx_rs::Result<()> {
    let opened = cmi_docx_rs::Docx::from_bytes(MINUTES)?;
    let before = parts(MINUTES);
    let after = parts(&opened.to_bytes()?);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (name, payload) in before {
        assert!(after[&name] == payload, "changed part: {name}");
    }
    let document = Xml::parse(std::str::from_utf8(&after["word/document.xml"]).unwrap()).unwrap();
    let body = document
        .descendants()
        .find(|n| n.has_tag_name((W, "body")))
        .unwrap();
    assert!(
        body.children()
            .any(|n| n.has_tag_name((W, "p")) && text(n) == "Café — Attendees: {{NAME}}")
    );
    Ok(())
}

#[test]
fn replace_format_and_insert_into_an_independently_authored_template() -> cmi_docx_rs::Result<()> {
    use cmi_docx_rs::{Block, Child, Docx, Error, Paragraph, RunFormat};
    use futures_executor::block_on;

    let mut doc = Docx::from_bytes(MINUTES)?;
    assert_eq!(doc.replace_literal("{{NAME}}", "Zoë")?, 3);
    let find = |doc: &Docx, text: &str| {
        doc.find_body_paragraph(|p| p.text.contains(text))?
            .ok_or_else(|| Error::message(format!("missing {text}")))
    };
    let attendee = find(&doc, "Zoë")?;
    let start = attendee.text.chars().position(|c| c == 'Z').unwrap();
    doc.replace_range(&attendee.handle, start..start + 1, "Chl", None)?;
    let ordinal = find(&doc, "21st")?;
    doc.style_literal(
        &ordinal.handle,
        "st",
        &RunFormat {
            superscript: Some(true),
            color: Some([9, 8, 7]),
            ..Default::default()
        },
    )?;
    let anchor = find(&doc, "Decisions")?.handle;
    let failed = Block::deferred(async { Err(Error::message("unavailable")) });
    let before = doc.to_bytes()?;
    assert!(block_on(doc.insert_block_before(&anchor, failed, None)).is_err());
    assert_eq!(parts(&doc.to_bytes()?), parts(&before));

    let deferred = Paragraph::new(Child::deferred(async { Ok("New agenda item".to_owned()) }));
    block_on(doc.insert_block_before(&anchor, deferred, None))?;
    let bytes = doc.to_bytes()?;
    let after = Docx::from_bytes(&bytes)?;
    let labels = after
        .body_paragraphs()?
        .into_iter()
        .map(|p| p.text)
        .collect::<Vec<_>>();
    assert!(
        labels
            .windows(2)
            .any(|w| w == ["New agenda item", "Decisions"])
    );
    assert!(labels.iter().any(|t| t == "Café — Attendees: Chloë"));
    assert!(!labels.iter().any(|t| t.contains("Agenda item")));
    assert!(
        find(&after, "21st")?
            .runs
            .iter()
            .any(|r| r.text == "st" && r.superscript && r.color == Some([9, 8, 7]))
    );
    assert_eq!(
        after.default_header_paragraphs(0)?.unwrap()[0].text,
        "Minutes for Zoë"
    );
    assert_eq!(
        after.default_footer_paragraphs(0)?.unwrap()[0].text,
        "Prepared for Zoë"
    );

    let original = parts(MINUTES);
    let result = parts(&bytes);
    for (name, value) in &original {
        if !["word/document.xml", "word/header1.xml", "word/footer1.xml"].contains(&name.as_str()) {
            assert!(result[name] == *value, "changed unrelated payload: {name}");
        }
    }
    let main = Xml::parse(std::str::from_utf8(&result["word/document.xml"]).unwrap()).unwrap();
    assert!(
        main.descendants()
            .any(|n| n.has_tag_name(("urn:cmi-rs-docx:fixture", "marker")))
    );
    Ok(())
}

#[test]
fn inserts_a_table_and_two_captioned_images_before_the_same_heading() -> cmi_docx_rs::Result<()> {
    use cmi_docx_rs::{Cell, Docx, Image, Paragraph, Row, Sequence, Table};
    let mut doc = Docx::from_bytes(MINUTES)?;
    let anchor = doc
        .find_body_paragraph(|p| p.text == "Decisions")?
        .unwrap()
        .handle;
    let source = doc.part("word/media/logo.png").unwrap();
    let picture = |title: &str| {
        Paragraph::default().inline(Image {
            title: Some(title.to_owned()),
            width_emu: Some(1_828_800),
            height_emu: Some(457_200),
            ..Image::png(source)
        })
    };
    let table = Table::new().row(Row::new().cell(Cell::new().block(Paragraph::new("Recorded by"))));
    let group = Sequence::new()
        .child(table)
        .child(picture("Chair"))
        .child(Paragraph::new("Chair"))
        .child(picture("Secretary"))
        .child(Paragraph::new("Secretary"));
    let resolved = futures_executor::block_on(group.resolve_blocks())?;
    doc.insert_before(&anchor, &resolved, None)?;

    let bytes = doc.to_bytes()?;
    let archive = parts(&bytes);
    let xml = Xml::parse(std::str::from_utf8(&archive["word/document.xml"]).unwrap()).unwrap();
    let body = xml
        .descendants()
        .find(|n| n.has_tag_name((W, "body")))
        .unwrap();
    let blocks: Vec<_> = body.children().filter(|n| n.is_element()).collect();
    let i = blocks
        .iter()
        .position(|n| text(*n) == "Recorded by")
        .unwrap();
    assert!(blocks[i].has_tag_name((W, "tbl")));
    for (offset, caption) in [(1, "Chair"), (3, "Secretary")] {
        assert!(
            blocks[i + offset]
                .descendants()
                .any(|n| n.has_tag_name((W, "drawing")))
        );
        assert_eq!(text(blocks[i + offset + 1]), caption);
    }
    assert_eq!(text(blocks[i + 5]), "Decisions");
    assert_eq!(
        archive["word/media/logo.png"],
        parts(MINUTES)["word/media/logo.png"]
    );
    Ok(())
}
