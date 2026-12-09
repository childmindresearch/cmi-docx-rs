use std::{
    io::{Cursor, Write},
    ops::Range,
};

use cmi_rs_docx::{
    BlockData, CellData, Docx, Image, InlineData, ParagraphData, RunData, RunFormat, TableData,
    VerticalMerge,
    edit::{Block, CommentAnchorKind},
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OPAQUE: &str = "<x:widget x:attr='  signed &amp; sealed  '><w:p><w:r><w:t>{{NAME}}</w:t></w:r></w:p></x:widget>";
const BOOKMARK: &str = "<w:bookmarkStart w:name='sign' w:id='7'/><w:bookmarkEnd w:id='7'/>";
const DRAWING: &str = "<w:r><w:drawing><x:foreign x:key='1'/></w:drawing></w:r>";
const HEADER: &str = "<w:tbl><w:tblGrid><w:gridCol w:w='1200'/><w:gridCol w:w='1200'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:gridSpan w:val='2'/><w:vMerge w:val='restart'/></w:tcPr><w:p><w:r><w:t>{{NA</w:t></w:r><w:r><w:t>ME}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:gridSpan w:val='2'/><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>";
const BODY: &str = "<w:p><w:r><w:t>É😀 {{NA</w:t></w:r><w:proofErr w:type='spellStart'/><w:r><w:rPr><w:color w:val='FF0000'/></w:rPr><w:t>ME}} &amp; {{NAME}}</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{{NAME}}</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";

fn fixture(extra_body: &str) -> Docx {
    let main = format!(
        "<w:document xmlns:w='{W}' xmlns:r='{R}' xmlns:x='urn:test'><w:body>{BODY}<w:p/><w:p><w:pPr><w:pStyle w:val='Heading1'/></w:pPr>{BOOKMARK}<w:r><w:t>Anchor</w:t></w:r>{DRAWING}</w:p>{OPAQUE}{extra_body}<w:p><w:pPr><w:sectPr><w:headerReference w:type='default' r:id='hdr'/><w:footerReference w:type='default' r:id='foot1'/></w:sectPr></w:pPr></w:p><w:sectPr><w:footerReference w:type='default' r:id='foot2'/></w:sectPr></w:body></w:document>"
    );
    let root_rels = format!(
        "<Relationships xmlns='{PKG}'><Relationship Id='doc' Type='{R}/officeDocument' Target='custom/main.xml'/></Relationships>"
    );
    let main_rels = format!(
        "<Relationships xmlns='{PKG}'><Relationship Id='hdr' Type='{R}/header' Target='../word/header.xml'/><Relationship Id='foot1' Type='{R}/footer' Target='../word/footer1.xml'/><Relationship Id='foot2' Type='{R}/footer' Target='../word/footer2.xml'/></Relationships>"
    );
    let header = format!("<w:hdr xmlns:w='{W}'>{HEADER}</w:hdr>");
    let footer1 =
        format!("<w:ftr xmlns:w='{W}'><w:p><w:pPr><w:jc w:val='right'/></w:pPr></w:p></w:ftr>");
    let footer2 = format!("<w:ftr xmlns:w='{W}'><w:p><w:r><w:t>Keep</w:t></w:r></w:p></w:ftr>");
    zip_doc(&[
        ("_rels/.rels", &root_rels),
        (
            "[Content_Types].xml",
            "<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'><Default Extension='xml' ContentType='application/xml'/><Default Extension='rels' ContentType='application/vnd.openxmlformats-package.relationships+xml'/><Override PartName='/custom/main.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml'/></Types>",
        ),
        ("custom/main.xml", &main),
        ("custom/_rels/main.xml.rels", &main_rels),
        ("word/header.xml", &header),
        ("word/footer1.xml", &footer1),
        ("word/footer2.xml", &footer2),
        (
            "customXml/item.xml",
            "<opaque value='&amp;'> keep </opaque>",
        ),
    ])
}

fn zip_doc(parts: &[(&str, &str)]) -> Docx {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    Docx::from_bytes(&zip.finish().unwrap().into_inner()).unwrap()
}

fn xml<'a>(doc: &'a Docx, part: &str) -> &'a str {
    std::str::from_utf8(doc.part(part).unwrap()).unwrap()
}

#[test]
fn inspects_body_order_without_leaking_table_or_opaque_text() {
    let doc = fixture("");
    let paragraphs = doc.body_paragraphs().unwrap();
    assert_eq!(
        paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>(),
        ["É😀 {{NAME}} & {{NAME}}", "", "Anchor", ""]
    );
    assert_eq!(paragraphs[2].style.as_deref(), Some("Heading1"));
    let blocks = doc.body_blocks().unwrap();
    assert!(matches!(&blocks[1], Block::Table(t) if t.rows.len() == 1));
    assert!(matches!(&blocks[4], Block::Opaque(o) if o.xml == OPAQUE));
    let header = doc.default_header_blocks(1).unwrap().unwrap();
    let Block::Table(table) = &header[0] else {
        panic!("table missing")
    };
    assert_eq!(table.column_widths_twips, [Some(1200), Some(1200)]);
    assert_eq!(table.rows[0].cells[0].grid_span, 2);
    assert_eq!(
        table.rows[0].cells[0].vertical_merge,
        Some(VerticalMerge::Restart)
    );
    assert_eq!(
        table.rows[1].cells[0].vertical_merge,
        Some(VerticalMerge::Continue)
    );
}

#[test]
fn replaces_split_and_repeated_tokens_in_default_parts_without_touching_opaque_xml() {
    let mut doc = fixture("");
    let unchanged = [
        "_rels/.rels",
        "custom/_rels/main.xml.rels",
        "customXml/item.xml",
        "word/footer2.xml",
    ]
    .map(|name| (name, doc.part(name).unwrap().to_vec()));
    assert_eq!(doc.replace_literal("{{NAME}}", " Zoë <&> ").unwrap(), 4);
    let doc = Docx::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    assert_eq!(
        doc.body_paragraphs().unwrap()[0].text,
        "É😀  Zoë <&>  &  Zoë <&> "
    );
    assert!(xml(&doc, "word/header.xml").contains(" Zoë &lt;&amp;&gt; "));
    let main = xml(&doc, doc.main_part_name());
    assert!(main.contains(OPAQUE));
    assert!(main.contains(BOOKMARK));
    assert!(main.contains(DRAWING));
    assert!(main.contains("<w:proofErr w:type='spellStart'/>"));
    for (name, original) in unchanged {
        assert_eq!(doc.part(name), Some(original.as_slice()));
    }
}

#[test]
fn replaces_unicode_ranges_and_reports_patched_and_adjacent_run_colors() {
    let mut doc = fixture("");
    let handle = doc.body_paragraphs().unwrap().remove(0).handle;
    let format = RunFormat {
        color: Some([0x12, 0x34, 0x56]),
        superscript: Some(true),
        ..RunFormat::default()
    };
    doc.replace_range(&handle, 3..11, "21st", None).unwrap();
    assert_eq!(doc.paragraph(&handle).unwrap().text, "É😀 21st & {{NAME}}");
    assert_eq!(doc.style_literal(&handle, "st", &format).unwrap(), 1);
    let inspected = doc.paragraph(&handle).unwrap();
    assert_eq!(
        inspected
            .runs
            .iter()
            .map(|r| (&*r.text, r.color, r.superscript))
            .collect::<Vec<_>>(),
        [
            ("É😀 21", None, false),
            ("st", Some([0x12, 0x34, 0x56]), true),
            (" & {{NAME}}", Some([0xff, 0, 0]), false),
        ]
    );
    let main = xml(&doc, doc.main_part_name());
    assert!(main.contains("<w:color w:val=\"123456\"/>"));
    assert!(main.contains("<w:vertAlign w:val=\"superscript\"/>"));
    let invalid = Range { start: 9, end: 2 };
    let old = main.to_owned();
    assert!(doc.replace_range(&handle, invalid, "wrong", None).is_err());
    assert!(doc.replace_range(&handle, 0..99, "wrong", None).is_err());
    assert_eq!(xml(&doc, doc.main_part_name()), old);
}

#[test]
fn styles_repeated_matches_within_one_run_without_styling_the_gap() {
    let mut doc = fixture("<w:p><w:r><w:t>1st &amp; 3st</w:t></w:r></w:p>");
    let paragraph = doc
        .find_body_paragraph(|p| p.text == "1st & 3st")
        .unwrap()
        .unwrap();
    let style = RunFormat {
        superscript: Some(true),
        ..RunFormat::default()
    };
    assert_eq!(
        doc.style_literal(&paragraph.handle, "st", &style).unwrap(),
        2
    );
    let edited = doc.paragraph(&paragraph.handle).unwrap();
    assert_eq!(
        edited
            .runs
            .iter()
            .map(|r| (r.text.as_str(), r.superscript))
            .collect::<Vec<_>>(),
        [("1", false), ("st", true), (" & 3", false), ("st", true)]
    );
}

#[test]
fn styles_suffix_across_adjacent_text_children_and_preserves_the_marker() {
    let mut doc = fixture(
        "<w:p><w:r><w:rPr><w:color w:val='000011'/></w:rPr><w:t>😀21</w:t><w:lastRenderedPageBreak/><w:t>s</w:t><w:t>t next</w:t></w:r></w:p>",
    );
    let handle = doc
        .find_body_paragraph(|p| p.text == "😀21st next")
        .unwrap()
        .unwrap()
        .handle;
    let blue = RunFormat {
        color: Some([0, 0, 255]),
        ..RunFormat::default()
    };
    doc.style_range(&handle, 3..5, &blue).unwrap();
    let runs = doc.paragraph(&handle).unwrap().runs;
    assert_eq!(
        runs.iter()
            .map(|run| (run.text.as_str(), run.color))
            .collect::<Vec<_>>(),
        [
            ("😀21", Some([0, 0, 17])),
            ("st", blue.color),
            (" next", Some([0, 0, 17])),
        ]
    );
    let main = xml(&doc, doc.main_part_name());
    assert_eq!(main.matches("<w:lastRenderedPageBreak/>").count(), 1);
    assert!(main.contains("<w:t>😀21</w:t><w:lastRenderedPageBreak/>"));
    assert!(main.contains("<w:t>s</w:t><w:t xml:space=\"preserve\">t</w:t>"));
}

#[test]
fn styles_suffix_in_a_rendered_run_with_a_line_break() {
    let content = cmi_rs_docx::Content {
        sections: vec![cmi_rs_docx::SectionData {
            blocks: vec![paragraph("line\n21st")],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut doc = content.to_docx().unwrap();
    let handle = doc.body_paragraphs().unwrap().remove(0).handle;
    let superscript = RunFormat {
        superscript: Some(true),
        ..RunFormat::default()
    };
    doc.style_range(&handle, 7..9, &superscript).unwrap();
    let runs = doc.paragraph(&handle).unwrap().runs;
    assert_eq!(
        runs.iter()
            .map(|run| (run.text.as_str(), run.superscript))
            .collect::<Vec<_>>(),
        [("line\n21", false), ("st", true)]
    );
}

#[test]
fn styles_separate_literal_matches_in_one_mixed_run() {
    let mut doc =
        fixture("<w:p><w:r><w:t>1st</w:t><w:br/><w:t>2nd</w:t><w:tab/><w:t>3st</w:t></w:r></w:p>");
    let handle = doc
        .find_body_paragraph(|p| p.text == "1st\n2nd\t3st")
        .unwrap()
        .unwrap()
        .handle;
    let superscript = RunFormat {
        superscript: Some(true),
        ..RunFormat::default()
    };
    assert_eq!(doc.style_literal(&handle, "st", &superscript).unwrap(), 2);
    let runs = doc.paragraph(&handle).unwrap().runs;
    assert_eq!(
        runs.iter()
            .map(|r| (&*r.text, r.superscript))
            .collect::<Vec<_>>(),
        [
            ("1", false),
            ("st", true),
            ("\n2nd\t3", false),
            ("st", true)
        ]
    );
}

#[test]
fn replaces_and_formats_a_range_spanning_text_and_controls_in_one_run() {
    let mut doc =
        fixture("<w:p><w:r><w:t>Éab</w:t><w:br/><w:t>cd</w:t><w:tab/><w:t>ef</w:t></w:r></w:p>");
    let handle = doc
        .find_body_paragraph(|p| p.text == "Éab\ncd\tef")
        .unwrap()
        .unwrap()
        .handle;
    let color = RunFormat {
        color: Some([1, 2, 3]),
        ..RunFormat::default()
    };
    doc.replace_range(&handle, 2..7, "x\ny", Some(&color))
        .unwrap();
    let runs = doc.paragraph(&handle).unwrap().runs;
    assert_eq!(
        runs.iter().map(|r| (&*r.text, r.color)).collect::<Vec<_>>(),
        [("Éa", None), ("x\ny", color.color), ("ef", None)]
    );
}

#[test]
fn reads_word_controls_like_python_docx_without_editing_across_layout_breaks() {
    let mut doc = fixture(concat!(
        "<w:p><w:r><w:t>A</w:t><w:br w:type='page'/><w:t>B</w:t><w:br w:type='column'/><w:t>C</w:t>",
        "<w:br/><w:br w:type='textWrapping'/><w:cr/><w:ptab w:alignment='left' w:relativeTo='margin' w:leader='none'/><w:noBreakHyphen/></w:r></w:p>",
    ));
    let handle = doc
        .find_body_paragraph(|p| p.text == "ABC\n\n\n\t-")
        .unwrap()
        .unwrap()
        .handle;
    let style = RunFormat {
        superscript: Some(true),
        ..RunFormat::default()
    };
    let before = doc.part(doc.main_part_name()).unwrap().to_vec();
    assert!(doc.style_range(&handle, 0..2, &style).is_err());
    assert!(doc.style_literal(&handle, "AB", &style).is_err());
    assert!(doc.replace_literal("BC", "x").is_err());
    assert!(doc.replace_range(&handle, 2..2, "x", Some(&style)).is_err());
    assert!(doc.replace_range(&handle, 1..3, "x", None).is_err());
    assert_eq!(doc.part(doc.main_part_name()).unwrap(), before);
    doc.style_range(&handle, 1..2, &style).unwrap();
    let main = xml(&doc, doc.main_part_name());
    assert_eq!(main.matches("<w:br w:type='page'/>").count(), 1);
    assert_eq!(main.matches("<w:br w:type='column'/>").count(), 1);
    assert_eq!(doc.paragraph(&handle).unwrap().text, "ABC\n\n\n\t-");
}

#[test]
fn sets_and_styles_first_default_footer_without_touching_second() {
    let mut doc = fixture("");
    let handle = doc
        .default_footer_paragraphs(0)
        .unwrap()
        .unwrap()
        .remove(0)
        .handle;
    let second = doc.part("word/footer2.xml").unwrap().to_vec();
    doc.set_paragraph_text(&handle, "Font Colors: Template & Testing")
        .unwrap();
    doc.style_literal(
        &handle,
        "Testing",
        &RunFormat {
            color: Some([0, 0, 0xff]),
            ..RunFormat::default()
        },
    )
    .unwrap();
    assert!(xml(&doc, "word/footer1.xml").contains("<w:jc w:val='right'/>"));
    assert_eq!(
        doc.paragraph(&handle).unwrap().runs.last().unwrap().color,
        Some([0, 0, 0xff])
    );
    doc.clear_paragraph(&handle).unwrap();
    assert!(doc.paragraph(&handle).unwrap().text.is_empty());
    assert_eq!(doc.part("word/footer2.xml"), Some(second.as_slice()));
}

#[test]
fn rejects_crossing_opaque_markup_and_foreign_handles_without_partial_changes() {
    let mut doc = fixture(
        "<w:p><w:r><w:t>{{NA</w:t></w:r><w:fldSimple w:instr='PAGE'/><w:r><w:t>ME}}</w:t></w:r></w:p>",
    );
    let original = xml(&doc, doc.main_part_name()).to_owned();
    let anchor = doc
        .find_body_paragraph(|p| p.text == "Anchor")
        .unwrap()
        .unwrap()
        .handle;
    let foreign = fixture("").body_paragraphs().unwrap().remove(0).handle;
    assert!(doc.replace_range(&foreign, 0..1, "X", None).is_err());
    assert!(doc.set_paragraph_text(&anchor, "X").is_err());
    assert!(doc.replace_literal("{{NAME}}", "X").is_err());
    assert_eq!(xml(&doc, doc.main_part_name()), original);
    doc.replace_range(&anchor, 0..6, "New", None).unwrap();
    assert_eq!(doc.paragraph(&anchor).unwrap().text, "New");
    assert!(xml(&doc, doc.main_part_name()).contains(DRAWING));
}

#[test]
fn refuses_to_change_complex_field_results_in_a_later_paragraph() {
    let mut doc = fixture(concat!(
        "<w:p><w:r><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText><w:fldChar w:fldCharType='separate'/></w:r></w:p>",
        "<w:p><w:r><w:t>Page result</w:t></w:r></w:p>",
        "<w:p><w:r><w:fldChar w:fldCharType='end'/></w:r></w:p>",
    ));
    let result = doc
        .find_body_paragraph(|p| p.text == "Page result")
        .unwrap()
        .unwrap();
    assert!(
        doc.replace_range(&result.handle, 0..4, "New", None)
            .is_err()
    );
    assert!(
        doc.insert_before(&result.handle, &[paragraph("New")], None)
            .is_err()
    );
    assert_eq!(doc.paragraph(&result.handle).unwrap().text, "Page result");
}

#[test]
fn splitting_a_run_does_not_duplicate_header_layout_markers_or_change_other_properties() {
    let mut doc = fixture(
        "<w:p><w:r><w:rPr><w:b/><w:color w:val='ABCDEF' w:themeColor='accent1'/></w:rPr><w:lastRenderedPageBreak/><w:t>21st next</w:t></w:r></w:p>",
    );
    let paragraph = doc
        .find_body_paragraph(|p| p.text.starts_with("21st"))
        .unwrap()
        .unwrap();
    doc.style_range(
        &paragraph.handle,
        2..4,
        &RunFormat {
            color: Some([0, 0, 0]),
            superscript: Some(true),
            ..RunFormat::default()
        },
    )
    .unwrap();
    let tree = roxmltree::Document::parse(xml(&doc, doc.main_part_name())).unwrap();
    let marker = tree
        .descendants()
        .find(|node| node.has_tag_name((W, "lastRenderedPageBreak")))
        .unwrap();
    let paragraph = marker.parent().unwrap().parent().unwrap();
    let count = |local| {
        paragraph
            .descendants()
            .filter(|node| node.has_tag_name((W, local)))
            .count()
    };
    assert_eq!(count("lastRenderedPageBreak"), 1);
    assert_eq!(count("b"), 3);
    let colors = paragraph
        .descendants()
        .filter(|node| node.has_tag_name((W, "color")))
        .collect::<Vec<_>>();
    assert_eq!(
        colors
            .iter()
            .map(|color| color.attribute((W, "themeColor")))
            .collect::<Vec<_>>(),
        [Some("accent1"), None, Some("accent1")]
    );
}

fn paragraph(text: &str) -> BlockData {
    BlockData::Paragraph(ParagraphData {
        inlines: vec![InlineData::Text(RunData {
            text: text.into(),
            ..RunData::default()
        })],
        ..ParagraphData::default()
    })
}

#[test]
fn inserts_ordered_blocks_and_rolls_back_on_render_failure() {
    let mut doc = fixture("");
    let anchor = doc
        .find_body_paragraph(|p| p.text.starts_with("Anc"))
        .unwrap()
        .unwrap()
        .handle;
    let assets_before = doc
        .part_names()
        .map(|name| (name.to_owned(), doc.part(name).unwrap().to_vec()))
        .collect::<Vec<_>>();
    let bad = BlockData::Paragraph(ParagraphData {
        inlines: vec![InlineData::Image(Image::png(vec![0u8]))],
        ..ParagraphData::default()
    });
    let mut earlier = paragraph("commented");
    let BlockData::Paragraph(ref mut data) = earlier else {
        unreachable!()
    };
    data.comment = Some("review\nthis".into());
    assert!(
        doc.insert_after(&anchor, &[earlier.clone(), bad], Some("Editor"))
            .is_err()
    );
    assert_eq!(
        doc.part_names()
            .map(|name| (name.to_owned(), doc.part(name).unwrap().to_vec()))
            .collect::<Vec<_>>(),
        assets_before
    );
    let table = BlockData::Table(TableData {
        rows: vec![vec![CellData {
            blocks: vec![paragraph("cell")],
            ..CellData::default()
        }]],
        ..TableData::default()
    });
    doc.insert_before(&anchor, &[earlier, table], Some("Editor"))
        .unwrap();
    assert!(doc.paragraph(&anchor).is_err());
    let anchor = doc
        .find_body_paragraph(|p| p.text.contains("nchor"))
        .unwrap()
        .unwrap()
        .handle;
    doc.insert_after(&anchor, &[paragraph("After 1"), paragraph("After 2")], None)
        .unwrap();
    let doc = Docx::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let blocks = doc.body_blocks().unwrap();
    assert!(matches!(&blocks[1], Block::Table(_)));
    assert!(matches!(&blocks[3], Block::Paragraph(p) if p.text == "commented"));
    assert!(matches!(&blocks[4], Block::Table(_)));
    assert!(matches!(&blocks[5], Block::Paragraph(p) if p.text == "Anchor"));
    assert!(matches!(&blocks[6], Block::Paragraph(p) if p.text == "After 1"));
    assert!(matches!(&blocks[7], Block::Paragraph(p) if p.text == "After 2"));
    let Block::Paragraph(p) = &blocks[3] else {
        unreachable!()
    };
    assert_eq!(
        p.comment_anchors
            .iter()
            .map(|a| (a.kind, a.offset))
            .collect::<Vec<_>>(),
        [
            (CommentAnchorKind::Start, 0),
            (CommentAnchorKind::End, 9),
            (CommentAnchorKind::Reference, 9),
        ]
    );
    assert_eq!(doc.comments().unwrap()[0].text, "review\nthis");
}
