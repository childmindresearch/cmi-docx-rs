use std::io::{Cursor, Read, Write};

use cmi_docx_rs::*;
use roxmltree::{Document, Node};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn part(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut data = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut data).unwrap();
    data
}

fn xml(bytes: &[u8], name: &str) -> String {
    String::from_utf8(part(bytes, name)).unwrap()
}

fn child<'a, 'input>(node: Node<'a, 'input>, tag: &str) -> Node<'a, 'input> {
    node.children()
        .find(|node| node.has_tag_name((W, tag)))
        .unwrap_or_else(|| panic!("missing w:{tag} in {node:?}"))
}

fn paragraph(text: &str) -> BlockData {
    BlockData::Paragraph(ParagraphData {
        inlines: vec![InlineData::Text(RunData {
            text: text.into(),
            ..Default::default()
        })],
        ..Default::default()
    })
}

// Independent, 2 × 1 RGBA PNG; no encoder or external fixture needed.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 244, 34, 127, 138, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96, 128, 2, 0, 0, 9, 0, 1,
    251, 82, 184, 169, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn figure() -> InlineData {
    InlineData::Image(Image {
        width_emu: Some(300_000),
        title: Some("Scores & notes".into()),
        description: Some("A \"sample\" chart".into()),
        ..Image::png(PNG)
    })
}

#[test]
fn writes_summary_metadata_heading_and_selected_comment_range() {
    let content = Content {
        title: Some("Summary & review".into()),
        creator: Some("A < B".into()),
        comment_author: Some("Clinical \"team\"".into()),
        sections: vec![SectionData {
            blocks: vec![BlockData::Paragraph(ParagraphData {
                format: ParagraphFormat {
                    heading: Some(2),
                    ..Default::default()
                },
                inlines: vec![
                    InlineData::Text(RunData {
                        text: "Context: ".into(),
                        ..Default::default()
                    }),
                    InlineData::Text(RunData {
                        text: " score\r\n2\t ".into(),
                        format: RunFormat {
                            italic: Some(true),
                            superscript: Some(true),
                            color: Some([2, 10, 254]),
                            ..Default::default()
                        },
                        comment: Some("Check & verify\nDetail".into()),
                    }),
                    InlineData::PageBreak,
                ],
                ..Default::default()
            })],
            ..Default::default()
        }],
        ..Default::default()
    };

    let bytes = content.to_bytes().unwrap();
    let core_xml = xml(&bytes, "docProps/core.xml");
    let core = Document::parse(&core_xml).unwrap();
    let props: Vec<_> = core
        .root_element()
        .children()
        .filter_map(|node| node.text())
        .collect();
    assert_eq!(props, ["Summary & review", "A < B"]);
    let main_xml = xml(&bytes, "word/document.xml");
    let main = Document::parse(&main_xml).unwrap();
    let p = child(child(main.root_element(), "body"), "p");
    assert_eq!(
        child(child(p, "pPr"), "pStyle").attribute((W, "val")),
        Some("Heading2")
    );
    let children: Vec<_> = p.children().filter(Node::is_element).collect();
    assert_eq!(
        children
            .iter()
            .map(|n| n.tag_name().name())
            .collect::<Vec<_>>(),
        [
            "pPr",
            "r",
            "commentRangeStart",
            "r",
            "commentRangeEnd",
            "r",
            "r"
        ]
    );
    assert_eq!(child(children[1], "t").text(), Some("Context: "));
    assert_eq!(child(children[3], "t").text(), Some(" score"));
    assert_eq!(
        child(children[3], "t").attribute(("http://www.w3.org/XML/1998/namespace", "space")),
        Some("preserve")
    );
    child(children[3], "br");
    child(children[3], "tab");
    let rpr = child(children[3], "rPr");
    assert_eq!(child(rpr, "color").attribute((W, "val")), Some("020AFE"));
    assert_eq!(
        child(rpr, "vertAlign").attribute((W, "val")),
        Some("superscript")
    );
    assert_eq!(
        child(children[6], "br").attribute((W, "type")),
        Some("page")
    );

    let id = children[2].attribute((W, "id"));
    assert!(id.is_some());
    assert_eq!(children[4].attribute((W, "id")), id);
    assert_eq!(
        child(children[5], "commentReference").attribute((W, "id")),
        id
    );
    let comments_xml = xml(&bytes, "word/comments.xml");
    let comments = Document::parse(&comments_xml).unwrap();
    let comment = child(comments.root_element(), "comment");
    assert_eq!(comment.attribute((W, "id")), id);
    assert_eq!(comment.attribute((W, "author")), Some("Clinical \"team\""));
    assert_eq!(
        comment
            .descendants()
            .filter(|n| n.has_tag_name((W, "t")))
            .filter_map(|n| n.text())
            .collect::<Vec<_>>(),
        ["Check & verify", "Detail"]
    );
}

#[test]
fn writes_section_layout_story_relationships_and_scaled_picture() {
    let content = Content {
        sections: vec![
            SectionData {
                header: Some(vec![BlockData::Paragraph(ParagraphData {
                    comment: Some("Missing name".into()),
                    inlines: vec![InlineData::Text(RunData {
                        text: "Header".into(),
                        ..Default::default()
                    })],
                    ..Default::default()
                })]),
                footer: Some(vec![paragraph("First footer")]),
                blocks: vec![paragraph("First")],
                ..Default::default()
            },
            SectionData {
                properties: SectionProperties {
                    orientation: Some(Orientation::Landscape),
                    start: Some(SectionStart::Continuous),
                    margins: Margins {
                        left: Some(0),
                        right: Some(900),
                        ..Default::default()
                    },
                },
                footer: Some(vec![paragraph("Second footer")]),
                blocks: vec![BlockData::Paragraph(ParagraphData {
                    inlines: vec![figure()],
                    ..Default::default()
                })],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let bytes = content.to_bytes().unwrap();
    let main_xml = xml(&bytes, "word/document.xml");
    let main = Document::parse(&main_xml).unwrap();
    let body = child(main.root_element(), "body");
    let first = child(child(child(body, "p"), "pPr"), "sectPr");
    let last = child(body, "sectPr");
    assert_eq!(child(first, "type").attribute((W, "val")), Some("nextPage"));
    assert_eq!(
        child(last, "type").attribute((W, "val")),
        Some("continuous")
    );
    assert_eq!(
        child(last, "pgSz").attribute((W, "orient")),
        Some("landscape")
    );
    assert_eq!(child(last, "pgSz").attribute((W, "w")), Some("15840"));
    assert_eq!(child(last, "pgSz").attribute((W, "h")), Some("12240"));
    assert_eq!(child(last, "pgMar").attribute((W, "left")), Some("0"));
    assert_eq!(child(last, "pgMar").attribute((W, "right")), Some("900"));
    assert!(
        !last
            .children()
            .any(|n| n.has_tag_name((W, "headerReference")))
    );

    let rels_xml = xml(&bytes, "word/_rels/document.xml.rels");
    let rels = Document::parse(&rels_xml).unwrap();
    let target = |id| {
        rels.root_element()
            .children()
            .find(|n| n.has_tag_name((RELS, "Relationship")) && n.attribute("Id") == id)
            .unwrap()
            .attribute("Target")
            .unwrap()
    };
    for (section, tag, text) in [
        (first, "headerReference", "Header"),
        (first, "footerReference", "First footer"),
        (last, "footerReference", "Second footer"),
    ] {
        let rel = target(child(section, tag).attribute((R, "id")));
        let story = xml(&bytes, &format!("word/{rel}"));
        let story = Document::parse(&story).unwrap();
        assert_eq!(
            child(child(child(story.root_element(), "p"), "r"), "t").text(),
            Some(text)
        );
        if tag == "headerReference" {
            let start = child(child(story.root_element(), "p"), "commentRangeStart");
            let comments_xml = xml(&bytes, "word/comments.xml");
            let comments = Document::parse(&comments_xml).unwrap();
            let definition = child(comments.root_element(), "comment");
            assert_eq!(start.attribute((W, "id")), definition.attribute((W, "id")));
            assert!(
                definition
                    .descendants()
                    .any(|node| node.has_tag_name((W, "t")) && node.text() == Some("Missing name"))
            );
        }
    }
    let extent = body
        .descendants()
        .find(|n| n.has_tag_name((WP, "extent")))
        .unwrap();
    assert_eq!(extent.attribute("cx"), Some("300000"));
    assert_eq!(extent.attribute("cy"), Some("150000"));
    let props = body
        .descendants()
        .find(|n| n.has_tag_name((WP, "docPr")))
        .unwrap();
    assert_eq!(props.attribute("title"), Some("Scores & notes"));
    assert_eq!(props.attribute("descr"), Some("A \"sample\" chart"));
    let embed = body
        .descendants()
        .find_map(|node| node.attribute((R, "embed")));
    assert_eq!(part(&bytes, &format!("word/{}", target(embed))), PNG);
}

#[test]
fn writes_style_inheritance_and_grids_after_conditional_omissions() {
    for with_restart_row in [true, false] {
        let border = Border {
            side: BorderSide::Top,
            size_eighth_points: Some(12),
            color: Some([0, 0, 128]),
        };
        let merged = |merge| CellData {
            format: CellFormat {
                grid_span: Some(2),
                vertical_merge: Some(merge),
                vertical_alignment: Some(VerticalAlignment::Center),
                shading: Some([240, 240, 240]),
                borders: vec![border.clone()],
            },
            blocks: vec![BlockData::Paragraph(ParagraphData {
                comment: Some("Check score".into()),
                format: ParagraphFormat {
                    style: Some("Score note".into()),
                    page_break_before: Some(false),
                    ..Default::default()
                },
                inlines: vec![InlineData::Text(RunData {
                    text: "Score".into(),
                    ..Default::default()
                })],
            })],
        };
        let mut rows = Vec::new();
        if with_restart_row {
            rows.push(vec![merged(VerticalMerge::Restart), CellData::default()]);
        }
        rows.push(vec![]);
        rows.push(vec![merged(VerticalMerge::Continue)]);
        let content = Content {
            styles: vec![
                Style::Paragraph(ParagraphStyle {
                    name: "Normal".into(),
                    run: RunFormat {
                        font: Some("Arial".into()),
                        size_half_points: Some(20),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                Style::Paragraph(ParagraphStyle {
                    name: "Score note".into(),
                    based_on: Some("Normal".into()),
                    paragraph: ParagraphFormat {
                        alignment: Some(Alignment::Right),
                        left_indent_twips: Some(200),
                        first_line_indent_twips: Some(-100),
                        space_after_twips: Some(50),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                Style::Table(TableStyle {
                    name: "Score table".into(),
                    whole_table: TableRegionFormat {
                        run: RunFormat {
                            font: Some("Arial".into()),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    first_row: TableRegionFormat {
                        run: RunFormat {
                            bold: Some(true),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    first_column: TableRegionFormat {
                        alignment: Some(Alignment::Left),
                        ..Default::default()
                    },
                    top_left_cell: TableRegionFormat {
                        alignment: Some(Alignment::Center),
                        ..Default::default()
                    },
                }),
            ],
            sections: vec![SectionData {
                blocks: vec![BlockData::Table(TableData {
                    format: TableFormat {
                        style: Some("Score table".into()),
                        column_widths_twips: vec![1000, 800, 1200],
                        borders: vec![border],
                    },
                    rows,
                })],
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = content.to_bytes().unwrap();
        let main_xml = xml(&bytes, "word/document.xml");
        let main = Document::parse(&main_xml).unwrap();
        let table = child(child(main.root_element(), "body"), "tbl");
        let table_props = child(table, "tblPr");
        assert_eq!(
            child(table_props, "tblLayout").attribute((W, "type")),
            Some("fixed")
        );
        let grid: Vec<_> = child(table, "tblGrid")
            .children()
            .filter_map(|n| n.attribute((W, "w")))
            .collect();
        assert_eq!(grid, ["1000", "800", "1200"]);
        let rows: Vec<_> = table
            .children()
            .filter(|n| n.has_tag_name((W, "tr")))
            .collect();
        assert_eq!(rows.len(), if with_restart_row { 2 } else { 1 });
        let last = *rows.last().unwrap();
        assert_eq!(
            child(child(last, "trPr"), "gridAfter").attribute((W, "val")),
            Some("1")
        );
        let first_cell_props = child(child(rows[0], "tc"), "tcPr");
        assert_eq!(
            child(first_cell_props, "vMerge").attribute((W, "val")),
            Some("restart")
        );
        let cell = child(last, "tc");
        let props = child(cell, "tcPr");
        assert_eq!(
            child(props, "vMerge").attribute((W, "val")),
            Some(if with_restart_row {
                "continue"
            } else {
                "restart"
            })
        );
        assert_eq!(child(props, "tcW").attribute((W, "w")), Some("1800"));
        assert_eq!(child(props, "gridSpan").attribute((W, "val")), Some("2"));
        assert_eq!(child(props, "shd").attribute((W, "fill")), Some("F0F0F0"));
        assert_eq!(child(props, "vAlign").attribute((W, "val")), Some("center"));
        assert_eq!(
            child(child(props, "tcBorders"), "top").attribute((W, "sz")),
            Some("12")
        );
        let p = child(cell, "p");
        let style_id = child(child(p, "pPr"), "pStyle").attribute((W, "val"));
        assert_eq!(
            child(p, "commentRangeStart").attribute((W, "id")),
            child(p, "commentRangeEnd").attribute((W, "id"))
        );
        let styles_xml = xml(&bytes, "word/styles.xml");
        let styles = Document::parse(&styles_xml).unwrap();
        let style = |id| {
            styles
                .root_element()
                .children()
                .find(|n| n.has_tag_name((W, "style")) && n.attribute((W, "styleId")) == id)
                .unwrap()
        };
        let score = style(style_id);
        let normal = style(child(score, "basedOn").attribute((W, "val")));
        assert_eq!(
            child(child(normal, "rPr"), "rFonts").attribute((W, "ascii")),
            Some("Arial")
        );
        assert_eq!(
            child(child(score, "pPr"), "ind").attribute((W, "hanging")),
            Some("100")
        );
        let table_style = style(child(table_props, "tblStyle").attribute((W, "val")));
        let regions: Vec<_> = table_style
            .children()
            .filter(|n| n.has_tag_name((W, "tblStylePr")))
            .filter_map(|n| n.attribute((W, "type")))
            .collect();
        assert_eq!(regions, ["firstRow", "firstCol", "nwCell"]);
    }
}

#[test]
fn inserts_self_contained_blocks_without_reusing_imported_ids_or_parts() {
    const PACKAGE: &str = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>";
    let main = format!(
        "<d:document xmlns:d=\"{W}\" xmlns:w=\"urn:other\" xmlns:wp=\"{WP}\"><d:body><d:p><d:r><d:t>Anchor</d:t><d:drawing><wp:inline><wp:docPr id=\"1\" name=\"Original\"/></wp:inline></d:drawing></d:r><d:commentRangeStart d:id=\"1\"/><w:custom>untouched</w:custom></d:p></d:body></d:document>"
    );
    let comments = format!(
        "<d:comments xmlns:d=\"{W}\" xmlns:x=\"urn:extra\"><d:comment d:id=\"0\" d:author=\"Original\"><d:p><d:r><d:t>Old comment</d:t></d:r></d:p><x:marker /></d:comment></d:comments>"
    );
    let root_rel = format!(
        "<Relationships xmlns=\"{RELS}\"><Relationship Id=\"rId1\" Type=\"{R}/officeDocument\" Target=\"custom/report.xml\"/></Relationships>"
    );
    let doc_rels = format!(
        "<Relationships xmlns=\"{RELS}\"><Relationship Id=\"rId1\" Type=\"{R}/comments\" Target=\"../notes/legacy.xml\"/><Relationship Id=\"rId2\" Type=\"{R}/image\" Target=\"media/image1.png\"/></Relationships>"
    );
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("[Content_Types].xml", PACKAGE.as_bytes()),
        ("_rels/.rels", root_rel.as_bytes()),
        ("custom/report.xml", main.as_bytes()),
        ("custom/_rels/report.xml.rels", doc_rels.as_bytes()),
        ("notes/legacy.xml", comments.as_bytes()),
        ("custom/media/image1.png", PNG),
        ("arbitrary.xml", b"<custom>untouched</custom>"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    let mut doc = Docx::from_bytes(&zip.finish().unwrap().into_inner()).unwrap();
    let handle = &doc.body_paragraphs().unwrap()[0].handle;
    let block = BlockData::Paragraph(ParagraphData {
        comment: Some("New comment".into()),
        inlines: vec![figure()],
        ..Default::default()
    });
    doc.insert_before(handle, &[block], Some("New author"))
        .unwrap();
    let bytes = doc.to_bytes().unwrap();
    let xml_text = xml(&bytes, "custom/report.xml");
    let imported = Document::parse(&xml_text).unwrap();
    let body = child(imported.root_element(), "body");
    let new = child(body, "p");
    assert_eq!(
        new.descendants()
            .find(|n| n.has_tag_name((WP, "docPr")))
            .unwrap()
            .attribute("id"),
        Some("2")
    );
    assert_eq!(
        child(new, "commentRangeStart").attribute((W, "id")),
        Some("2")
    );
    assert_eq!(
        child(new, "commentRangeEnd").attribute((W, "id")),
        Some("2")
    );
    assert!(xml_text.contains("<w:custom>untouched</w:custom>"));
    assert_eq!(part(&bytes, "custom/media/image1.png"), PNG);
    assert_eq!(part(&bytes, "custom/media/image2.png"), PNG);
    assert_eq!(part(&bytes, "arbitrary.xml"), b"<custom>untouched</custom>");
    let comments_xml = xml(&bytes, "notes/legacy.xml");
    assert!(comments_xml.contains("<x:marker />"));
    let comments = Document::parse(&comments_xml).unwrap();
    let new_comment = comments
        .root_element()
        .children()
        .find(|n| n.attribute((W, "id")) == Some("2"))
        .unwrap();
    assert_eq!(new_comment.attribute((W, "author")), Some("New author"));
    let relationships_xml = xml(&bytes, "custom/_rels/report.xml.rels");
    let relationships = Document::parse(&relationships_xml).unwrap();
    let embed = new
        .descendants()
        .find_map(|node| node.attribute((R, "embed")))
        .unwrap();
    let relation = relationships
        .root_element()
        .children()
        .find(|n| n.attribute("Id") == Some(embed))
        .unwrap();
    assert_eq!(relation.attribute("Target"), Some("media/image2.png"));
}

#[test]
fn failed_picture_insertion_leaves_original_package_unchanged() {
    let mut doc = Content {
        sections: vec![SectionData {
            blocks: vec![paragraph("Anchor")],
            ..Default::default()
        }],
        ..Default::default()
    }
    .to_docx()
    .unwrap();
    let original = doc.to_bytes().unwrap();
    let handle = &doc.body_paragraphs().unwrap()[0].handle;
    let block = BlockData::Paragraph(ParagraphData {
        inlines: vec![figure(), InlineData::Image(Image::png(b"not a PNG"))],
        ..Default::default()
    });
    assert!(
        doc.insert_after(handle, &[block], None)
            .unwrap_err()
            .to_string()
            .contains("invalid PNG")
    );
    let edited = doc.to_bytes().unwrap();
    assert_eq!(
        xml(&edited, "word/document.xml"),
        xml(&original, "word/document.xml")
    );
    assert_eq!(
        xml(&edited, "word/_rels/document.xml.rels"),
        xml(&original, "word/_rels/document.xml.rels")
    );
    assert!(!doc.part_names().any(|name| name.ends_with("png")));
}

fn style_template(styles: Option<&str>) -> Docx {
    let main = format!(
        "<d:document xmlns:d=\"{W}\"><d:body><d:p><d:r><d:t>Anchor</d:t></d:r></d:p></d:body></d:document>"
    );
    let package = format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/custom/main.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>{}</Types>",
        if styles.is_some() {
            "<Override PartName=\"/shared/theme.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>"
        } else {
            ""
        }
    );
    let root_rels = format!(
        "<Relationships xmlns=\"{RELS}\"><Relationship Id=\"rId1\" Type=\"{R}/officeDocument\" Target=\"custom/main.xml\"/></Relationships>"
    );
    let styles_rels = format!(
        "<p:Relationships xmlns:p=\"{RELS}\"><!-- preserve --><p:Relationship Id=\"rId6\" Type=\"{R}/styles\" Target=\"../shared/theme.xml\"/></p:Relationships>"
    );
    let mut parts = vec![
        ("[Content_Types].xml", package.as_str()),
        ("_rels/.rels", &root_rels),
        ("custom/main.xml", &main),
    ];
    if let Some(styles) = styles {
        parts.extend([
            ("custom/_rels/main.xml.rels", styles_rels.as_str()),
            ("shared/theme.xml", styles),
        ]);
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    Docx::from_bytes(&zip.finish().unwrap().into_inner()).unwrap()
}

fn heading_and_grid() -> [BlockData; 2] {
    [
        BlockData::Paragraph(ParagraphData {
            format: ParagraphFormat {
                heading: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }),
        BlockData::Table(TableData {
            format: TableFormat {
                style: Some("Table Grid".into()),
                ..Default::default()
            },
            rows: vec![vec![CellData::default()]],
        }),
    ]
}

fn style_links(doc: &Docx) -> (String, String) {
    let main = Document::parse(std::str::from_utf8(doc.part("custom/main.xml").unwrap()).unwrap())
        .unwrap();
    let body = child(main.root_element(), "body");
    let heading = child(child(child(body, "p"), "pPr"), "pStyle")
        .attribute((W, "val"))
        .unwrap();
    let table = child(child(child(body, "tbl"), "tblPr"), "tblStyle")
        .attribute((W, "val"))
        .unwrap();
    (heading.to_owned(), table.to_owned())
}

#[test]
fn insertion_creates_only_referenced_builtin_styles_and_their_bases() {
    let mut doc = style_template(None);
    let anchor = doc.body_paragraphs().unwrap().remove(0).handle;
    doc.insert_before(&anchor, &heading_and_grid(), None)
        .unwrap();
    let styles =
        Document::parse(std::str::from_utf8(doc.part("custom/styles.xml").unwrap()).unwrap())
            .unwrap();
    let definitions: Vec<_> = styles
        .root_element()
        .children()
        .filter(|n| n.has_tag_name((W, "style")))
        .collect();
    let ids: Vec<_> = definitions
        .iter()
        .filter_map(|n| n.attribute((W, "styleId")))
        .collect();
    assert_eq!(ids, ["Normal", "Heading1", "TableNormal", "TableGrid"]);
    assert_eq!(
        child(definitions[1], "basedOn").attribute((W, "val")),
        Some("Normal")
    );
    assert_eq!(
        child(definitions[3], "basedOn").attribute((W, "val")),
        Some("TableNormal")
    );
    assert_eq!(style_links(&doc), ("Heading1".into(), "TableGrid".into()));
    let rels = Document::parse(
        std::str::from_utf8(doc.part("custom/_rels/main.xml.rels").unwrap()).unwrap(),
    )
    .unwrap();
    let relationship = rels.root_element().first_element_child().unwrap();
    assert_eq!(relationship.attribute("Target"), Some("styles.xml"));
    assert_eq!(
        relationship.attribute("Type"),
        Some(format!("{R}/styles").as_str())
    );
    assert!(
        std::str::from_utf8(doc.part("[Content_Types].xml").unwrap())
            .unwrap()
            .contains("PartName=\"/custom/styles.xml\"")
    );
    let styles = doc.part("custom/styles.xml").unwrap().to_vec();
    let anchor = doc.body_paragraphs().unwrap().pop().unwrap().handle;
    doc.insert_before(&anchor, &heading_and_grid(), None)
        .unwrap();
    assert_eq!(doc.part("custom/styles.xml").unwrap(), styles);
}

#[test]
fn styled_insertion_expands_a_self_closing_styles_root_in_place() {
    let existing =
        format!("<d:styles xmlns:d=\"{W}\" xmlns:x=\"urn:extra\" x:keep=\"yes\" /><!--tail-->");
    let mut doc = style_template(Some(&existing));
    let anchor = doc.body_paragraphs().unwrap().remove(0).handle;
    doc.insert_before(&anchor, &heading_and_grid(), None)
        .unwrap();
    let amended = std::str::from_utf8(doc.part("shared/theme.xml").unwrap()).unwrap();
    assert!(amended.starts_with(existing.split_once("/>").unwrap().0));
    assert!(amended.ends_with("</d:styles><!--tail-->"));
    assert_eq!(style_links(&doc), ("Heading1".into(), "TableGrid".into()));
    assert!(!doc.part_names().any(|part| part == "custom/styles.xml"));
}

#[test]
fn insertion_reuses_imported_names_and_appends_missing_styles_without_rewriting() {
    let existing = format!(
        "<?xml version=\"1.0\"?><s:styles xmlns:s=\"{W}\" xmlns:w=\"urn:other\"><!--keep--><s:style s:type=\"paragraph\" s:styleId=\"TitleLocal\"><s:name s:val=\"heading 1\"/><s:basedOn s:val=\"Normal\"/><w:private /></s:style><s:style s:type=\"table\" s:styleId=\"BaseLocal\" s:default=\"1\"><s:name s:val=\"Normal Table\"/></s:style><s:style s:type=\"character\" s:styleId=\"TableGrid\"/><s:style s:type=\"paragraph\" s:styleId=\"LocalCaption\"><s:name s:val=\"Local Caption\"/></s:style></s:styles><!--tail-->"
    );
    let mut doc = style_template(Some(&existing));
    let rels = doc.part("custom/_rels/main.xml.rels").unwrap().to_vec();
    let types = doc.part("[Content_Types].xml").unwrap().to_vec();
    let anchor = doc.body_paragraphs().unwrap().remove(0).handle;
    let mut blocks = heading_and_grid().to_vec();
    for name in ["Local Caption", "LocalCaption"] {
        blocks.push(BlockData::Paragraph(ParagraphData {
            format: ParagraphFormat {
                style: Some(name.into()),
                ..Default::default()
            },
            ..Default::default()
        }));
    }
    doc.insert_before(&anchor, &blocks, None).unwrap();
    assert_eq!(
        style_links(&doc),
        ("TitleLocal".into(), "TableGrid2".into())
    );
    assert_eq!(doc.part("custom/_rels/main.xml.rels").unwrap(), rels);
    assert_eq!(doc.part("[Content_Types].xml").unwrap(), types);
    let rendered = std::str::from_utf8(doc.part("shared/theme.xml").unwrap()).unwrap();
    let (prefix, suffix) = existing.split_once("</s:styles>").unwrap();
    assert!(rendered.starts_with(prefix));
    assert!(rendered.ends_with(&format!("</s:styles>{suffix}")));
    let styles = Document::parse(rendered).unwrap();
    let definitions: Vec<_> = styles
        .root_element()
        .children()
        .filter(|n| n.has_tag_name((W, "style")))
        .collect();
    let ids: Vec<_> = definitions
        .iter()
        .filter_map(|n| n.attribute((W, "styleId")))
        .collect();
    assert_eq!(
        ids,
        [
            "TitleLocal",
            "BaseLocal",
            "TableGrid",
            "LocalCaption",
            "Normal",
            "TableGrid2"
        ]
    );
    assert_eq!(
        child(definitions[5], "basedOn").attribute((W, "val")),
        Some("BaseLocal")
    );
    let main = Document::parse(std::str::from_utf8(doc.part("custom/main.xml").unwrap()).unwrap())
        .unwrap();
    assert_eq!(
        main.descendants()
            .filter(|n| n.has_tag_name((W, "pStyle")))
            .filter_map(|n| n.attribute((W, "val")))
            .collect::<Vec<_>>(),
        ["TitleLocal", "LocalCaption", "LocalCaption"]
    );
}

#[test]
fn unstyled_insertions_leave_all_other_payloads_unchanged_and_unknown_styles_error() {
    let styles = format!("<d:styles xmlns:d=\"{W}\" />");
    for styles in [None, Some(styles.as_str())] {
        let mut doc = style_template(styles);
        let original: Vec<_> = doc
            .part_names()
            .filter(|part| *part != "custom/main.xml")
            .map(|part| (part.to_owned(), doc.part(part).unwrap().to_vec()))
            .collect();
        let anchor = doc.body_paragraphs().unwrap().remove(0).handle;
        doc.insert_before(&anchor, &[paragraph("Plain")], None)
            .unwrap();
        assert_eq!(doc.part_names().count(), original.len() + 1);
        for (part, expected) in &original {
            assert_eq!(doc.part(part).unwrap(), expected);
        }
        let old_main = doc.part("custom/main.xml").unwrap().to_vec();
        let anchor = doc.body_paragraphs().unwrap().remove(0).handle;
        let bad = BlockData::Paragraph(ParagraphData {
            format: ParagraphFormat {
                style: Some("Missing caption".into()),
                ..Default::default()
            },
            ..Default::default()
        });
        let error = doc
            .insert_before(&anchor, &[heading_and_grid()[0].clone(), bad], None)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unknown paragraph style \"Missing caption\"")
        );
        assert_eq!(doc.part("custom/main.xml").unwrap(), old_main);
        assert_eq!(doc.part_names().count(), original.len() + 1);
        for (part, expected) in original {
            assert_eq!(doc.part(&part).unwrap(), expected);
        }
    }
}
