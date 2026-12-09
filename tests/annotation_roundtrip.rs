use std::io::{Cursor, Read};

use cmi_docx_rs::*;
use roxmltree::Document as Xml;
use zip::ZipArchive;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn part(archive: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> String {
    let mut xml = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn an_annotated_word_range_survives_saving_an_opened_document() -> Result<()> {
    let title = "Budget & audit";
    let note = "Check <units> & dates.";
    let input = Docx::from_bytes(include_bytes!("fixtures/minutes-template.docx"))?;
    let paragraphs: Vec<_> = input
        .body_paragraphs()?
        .into_iter()
        .map(|p| p.text.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(
        paragraphs,
        [
            "Meeting minutes",
            "Café — Attendees: {{NAME}}",
            "Meeting held on the 21st of May.",
            "Decisions",
            "Approve the project update."
        ]
    );

    let declaration = Document::new()
        .title(title)
        .creator("Committee")
        .comment_author("Editor")
        .section(
            Section::new()
                .block(Paragraph::heading(1, paragraphs[0].clone()))
                .block(
                    Paragraph::new("Item: ")
                        .run(Run::new("résumé").comment(note))
                        .run(Run::new(" (draft)")),
                ),
        );
    let document = futures_executor::block_on(declaration.resolve())?;
    let reopened = Docx::from_bytes(&document.to_bytes()?)?;
    let mut archive = ZipArchive::new(Cursor::new(reopened.to_bytes()?)).unwrap();
    let core = part(&mut archive, "docProps/core.xml");
    let metadata = Xml::parse(&core).unwrap();
    assert!(metadata.descendants().any(|n| {
        n.has_tag_name(("http://purl.org/dc/elements/1.1/", "title")) && n.text() == Some(title)
    }));

    let comments = part(&mut archive, "word/comments.xml");
    let comments = Xml::parse(&comments).unwrap();
    let comment = comments
        .descendants()
        .find(|n| n.has_tag_name((W, "comment")))
        .unwrap();
    assert_eq!(comment.attribute((W, "author")), Some("Editor"));
    assert!(
        comment
            .descendants()
            .any(|n| n.has_tag_name((W, "t")) && n.text() == Some(note))
    );

    let main = part(&mut archive, "word/document.xml");
    let main = Xml::parse(&main).unwrap();
    let id = comment.attribute((W, "id")).unwrap();
    let mut selected = false;
    let mut selected_text = String::new();
    for node in main.descendants().filter(|n| n.is_element()) {
        if node.has_tag_name((W, "commentRangeStart")) && node.attribute((W, "id")) == Some(id) {
            selected = true;
        } else if node.has_tag_name((W, "commentRangeEnd")) && node.attribute((W, "id")) == Some(id)
        {
            selected = false;
        } else if selected && node.has_tag_name((W, "t")) {
            selected_text.push_str(node.text().unwrap_or(""));
        }
    }
    assert_eq!(selected_text, "résumé");
    assert!(!selected);
    Ok(())
}
