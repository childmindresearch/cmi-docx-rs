use std::io::{Cursor, Read};

use cmi_docx_rs::*;
use roxmltree::{Document, Node};
use zip::ZipArchive;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";

// A complete 2x1 PNG makes proportional width-only sizing observable.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 244, 34, 127, 138, 0, 0, 0, 14, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 66, 255,
    1, 15, 249, 3, 253, 133, 17, 153, 118, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn text(text: &str) -> InlineData {
    InlineData::Text(RunData {
        text: text.into(),
        ..Default::default()
    })
}

fn paragraph(text: &str) -> BlockData {
    BlockData::Paragraph(ParagraphData {
        inlines: vec![self::text(text)],
        ..Default::default()
    })
}

fn cell(text: &str, format: CellFormat) -> CellData {
    CellData {
        format,
        blocks: vec![paragraph(text)],
    }
}

fn report(full: bool) -> Content {
    let border = Border {
        side: BorderSide::Top,
        size_eighth_points: Some(12),
        color: Some([0x12, 0x34, 0x56]),
    };
    let mut heading = ParagraphData {
        format: ParagraphFormat {
            heading: Some(1),
            page_break_before: Some(true),
            ..Default::default()
        },
        comment: Some("Confirm agenda".into()),
        inlines: vec![text("Meeting budget")],
    };
    heading.inlines.push(InlineData::Text(RunData {
        text: " — draft".into(),
        format: RunFormat {
            color: Some([0xA1, 0x23, 0x45]),
            bold: Some(true),
            ..Default::default()
        },
        comment: Some("Check draft amount".into()),
    }));
    let mut image = Image::png(PNG);
    image.width_emu = Some(914_400);
    image.title = Some("Budget chart".into());
    image.description = Some("Meeting budget chart".into());

    let mut rows = vec![vec![
        cell(
            "Budget items",
            CellFormat {
                grid_span: Some(2),
                shading: Some([0xDD, 0xEE, 0xFF]),
                ..Default::default()
            },
        ),
        cell("Amount", CellFormat::default()),
    ]];
    // The first available category must start the merge even when travel is absent.
    for (index, (category, amount)) in if full {
        vec![("Travel", "$200"), ("Catering", "$300")]
    } else {
        vec![("Catering", "$300")]
    }
    .into_iter()
    .enumerate()
    {
        let mut amount_cell = cell(amount, CellFormat::default());
        if category == "Catering" {
            amount_cell.blocks = vec![BlockData::Paragraph(ParagraphData {
                inlines: vec![InlineData::Text(RunData {
                    text: amount.into(),
                    comment: Some("Estimate pending".into()),
                    ..Default::default()
                })],
                ..Default::default()
            })];
        }
        rows.push(vec![
            cell(
                if index == 0 { "Costs" } else { "" },
                CellFormat {
                    vertical_merge: Some(if index == 0 {
                        VerticalMerge::Restart
                    } else {
                        VerticalMerge::Continue
                    }),
                    vertical_alignment: Some(VerticalAlignment::Center),
                    borders: vec![border.clone()],
                    ..Default::default()
                },
            ),
            cell(category, CellFormat::default()),
            amount_cell,
        ]);
    }

    let margins = Margins {
        top: Some(0),
        right: Some(0),
        bottom: Some(0),
        left: Some(0),
    };
    Content {
        title: Some("Meeting budget report".into()),
        comment_author: Some("Budget reviewer".into()),
        styles: vec![
            Style::Paragraph(ParagraphStyle {
                name: "Normal".into(),
                run: RunFormat {
                    font: Some("Arial".into()),
                    size_half_points: Some(22),
                    ..Default::default()
                },
                ..Default::default()
            }),
            Style::Paragraph(ParagraphStyle {
                name: "Heading 1".into(),
                based_on: Some("Normal".into()),
                run: RunFormat {
                    bold: Some(true),
                    size_half_points: Some(30),
                    ..Default::default()
                },
                ..Default::default()
            }),
            Style::Paragraph(ParagraphStyle {
                name: "Budget Body".into(),
                based_on: Some("Normal".into()),
                paragraph: ParagraphFormat {
                    alignment: Some(Alignment::Right),
                    space_after_twips: Some(120),
                    left_indent_twips: Some(360),
                    first_line_indent_twips: Some(-180),
                    ..Default::default()
                },
                run: RunFormat {
                    color: Some([0x12, 0x34, 0x56]),
                    underline: Some(true),
                    ..Default::default()
                },
            }),
            Style::Table(TableStyle {
                name: "Budget Grid".into(),
                whole_table: TableRegionFormat {
                    run: RunFormat {
                        bold: Some(true),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                first_row: TableRegionFormat {
                    run: RunFormat {
                        italic: Some(true),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                first_column: TableRegionFormat {
                    alignment: Some(Alignment::Right),
                    ..Default::default()
                },
                top_left_cell: TableRegionFormat {
                    run: RunFormat {
                        color: Some([0x12, 0x34, 0x56]),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            }),
        ],
        sections: vec![
            SectionData {
                properties: SectionProperties {
                    orientation: Some(Orientation::Portrait),
                    margins,
                    ..Default::default()
                },
                header: Some(vec![paragraph("Finance committee")]),
                blocks: vec![
                    BlockData::Paragraph(heading),
                    BlockData::Paragraph(ParagraphData {
                        format: ParagraphFormat {
                            style: Some("Budget Body".into()),
                            ..Default::default()
                        },
                        inlines: vec![text(if full {
                            "Complete budget"
                        } else {
                            "Travel data unavailable"
                        })],
                        ..Default::default()
                    }),
                    BlockData::Paragraph(ParagraphData {
                        inlines: vec![InlineData::Image(image)],
                        ..Default::default()
                    }),
                ],
                ..Default::default()
            },
            SectionData {
                properties: SectionProperties {
                    orientation: Some(Orientation::Landscape),
                    start: Some(SectionStart::NextPage),
                    margins,
                },
                blocks: vec![BlockData::Table(TableData {
                    format: TableFormat {
                        style: Some("Budget Grid".into()),
                        column_widths_twips: vec![1800, 2400, 1800],
                        borders: [
                            BorderSide::Top,
                            BorderSide::Right,
                            BorderSide::Bottom,
                            BorderSide::Left,
                            BorderSide::InsideHorizontal,
                            BorderSide::InsideVertical,
                        ]
                        .into_iter()
                        .map(|side| Border {
                            side,
                            ..border.clone()
                        })
                        .collect(),
                    },
                    rows,
                })],
                ..Default::default()
            },
            SectionData {
                properties: SectionProperties {
                    orientation: Some(Orientation::Portrait),
                    start: Some(SectionStart::NextPage),
                    margins,
                },
                blocks: vec![paragraph("End of report")],
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn part(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Vec<u8> {
    let mut data = Vec::new();
    zip.by_name(name)
        .unwrap_or_else(|_| panic!("missing part {name}"))
        .read_to_end(&mut data)
        .unwrap();
    data
}

fn xml_part(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> String {
    String::from_utf8(part(zip, name)).unwrap()
}

fn relationship(
    zip: &mut ZipArchive<Cursor<Vec<u8>>>,
    source: &str,
    kind: &str,
    id: Option<&str>,
) -> String {
    let (dir, file) = source.rsplit_once('/').unwrap_or(("", source));
    let rels = if source.is_empty() {
        "_rels/.rels".to_owned()
    } else if dir.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{dir}/_rels/{file}.rels")
    };
    let xml = xml_part(zip, &rels);
    let doc = Document::parse(&xml).unwrap();
    let matches: Vec<_> = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name((REL, "Relationship"))
                && n.attribute("Type")
                    .is_some_and(|t| t.rsplit('/').next() == Some(kind))
                && id.is_none_or(|id| n.attribute("Id") == Some(id))
        })
        .collect();
    assert_eq!(matches.len(), 1, "relationship {kind} {id:?}");
    let node = matches[0];
    assert_ne!(node.attribute("TargetMode"), Some("External"));
    let target = node.attribute("Target").unwrap();
    let mut components: Vec<&str> = if target.starts_with('/') || dir.is_empty() {
        vec![]
    } else {
        dir.split('/').collect()
    };
    for component in target.trim_start_matches('/').split('/') {
        match component {
            ".." => {
                components.pop().expect("target escapes package");
            }
            "." => {}
            _ => components.push(component),
        }
    }
    components.join("/")
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Node<'a, 'input> {
    node.children()
        .find(|n| n.has_tag_name((W, name)))
        .unwrap_or_else(|| panic!("missing {name} in {}", node.tag_name().name()))
}

fn val<'a>(node: Node<'a, '_>) -> &'a str {
    node.attribute((W, "val")).expect("missing w:val")
}

fn paragraph_with<'a, 'input>(doc: &'a Document<'input>, text: &str) -> Node<'a, 'input> {
    doc.descendants()
        .find(|n| {
            n.has_tag_name((W, "p"))
                && n.descendants()
                    .any(|t| t.has_tag_name((W, "t")) && t.text() == Some(text))
        })
        .unwrap_or_else(|| panic!("missing paragraph containing {text}"))
}

fn style<'a, 'input>(doc: &'a Document<'input>, name: &str) -> Node<'a, 'input> {
    doc.descendants()
        .find(|n| {
            n.has_tag_name((W, "style"))
                && n.children()
                    .any(|c| c.has_tag_name((W, "name")) && c.attribute((W, "val")) == Some(name))
        })
        .unwrap_or_else(|| panic!("missing style {name}"))
}

fn check_comment(
    paragraph: Node<'_, '_>,
    comments: &Document<'_>,
    expected: &str,
    run_text: Option<&str>,
) {
    let comment = comments
        .descendants()
        .find(|n| {
            n.has_tag_name((W, "comment"))
                && n.descendants()
                    .any(|t| t.has_tag_name((W, "t")) && t.text() == Some(expected))
        })
        .expect("comment text");
    let id = comment.attribute((W, "id")).unwrap();
    let descendants: Vec<_> = paragraph.descendants().collect();
    let pos = |tag| {
        descendants
            .iter()
            .position(|n| n.has_tag_name((W, tag)) && n.attribute((W, "id")) == Some(id))
            .unwrap_or_else(|| panic!("missing {tag} for {expected}"))
    };
    let start = pos("commentRangeStart");
    let end = pos("commentRangeEnd");
    assert!(
        start < end && end < pos("commentReference"),
        "invalid comment range for {expected}"
    );
    if let Some(run_text) = run_text {
        assert!(
            descendants[start + 1..end]
                .iter()
                .any(|n| n.has_tag_name((W, "t")) && n.text() == Some(run_text)),
            "comment does not cover {run_text}"
        );
    }
}

#[test]
fn meeting_budget_report_with_and_without_optional_data() {
    for full in [false, true] {
        let mut zip = ZipArchive::new(Cursor::new(
            report(full).to_bytes().expect("serialize report"),
        ))
        .unwrap();
        let main = relationship(&mut zip, "", "officeDocument", None);
        let styles_path = relationship(&mut zip, &main, "styles", None);
        let comments_path = relationship(&mut zip, &main, "comments", None);
        let xml = xml_part(&mut zip, &main);
        let styles_xml = xml_part(&mut zip, &styles_path);
        let comments_xml = xml_part(&mut zip, &comments_path);
        let doc = Document::parse(&xml).unwrap();
        let styles = Document::parse(&styles_xml).unwrap();
        let comments = Document::parse(&comments_xml).unwrap();

        let sections: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name((W, "sectPr")))
            .collect();
        assert_eq!(sections.len(), 3);
        for (index, section) in sections.iter().enumerate() {
            let size = child(*section, "pgSz");
            let width: u32 = size.attribute((W, "w")).unwrap().parse().unwrap();
            let height: u32 = size.attribute((W, "h")).unwrap().parse().unwrap();
            assert_eq!(width > height, index == 1, "section orientation");
            let margins = child(*section, "pgMar");
            for side in ["top", "right", "bottom", "left"] {
                assert_eq!(margins.attribute((W, side)), Some("0"));
            }
            if index > 0 {
                assert_eq!(val(child(*section, "type")), "nextPage");
            }
        }
        let header_ref = child(sections[0], "headerReference");
        let header_path = relationship(
            &mut zip,
            &main,
            "header",
            Some(
                header_ref
                    .attribute((R, "id"))
                    .expect("header relationship ID"),
            ),
        );
        let header_xml = xml_part(&mut zip, &header_path);
        let header = Document::parse(&header_xml).unwrap();
        paragraph_with(&header, "Finance committee");

        let heading = paragraph_with(&doc, "Meeting budget");
        let heading_props = child(heading, "pPr");
        let heading_style_id = val(child(heading_props, "pStyle"));
        let heading_style = styles
            .descendants()
            .find(|n| {
                n.has_tag_name((W, "style"))
                    && n.attribute((W, "styleId")) == Some(heading_style_id)
            })
            .expect("heading style definition");
        assert_eq!(
            val(child(heading_style, "name")).to_ascii_lowercase(),
            "heading 1"
        );
        assert_eq!(val(child(child(heading_style, "rPr"), "sz")), "30");
        child(heading_props, "pageBreakBefore");
        let colored_run = heading
            .descendants()
            .find(|n| {
                n.has_tag_name((W, "r"))
                    && n.descendants()
                        .any(|t| t.has_tag_name((W, "t")) && t.text() == Some(" — draft"))
            })
            .unwrap();
        assert_eq!(val(child(child(colored_run, "rPr"), "color")), "A12345");
        check_comment(heading, &comments, "Confirm agenda", Some("Meeting budget"));
        check_comment(heading, &comments, "Check draft amount", Some(" — draft"));

        let normal = style(&styles, "Normal");
        let body_style = style(&styles, "Budget Body");
        assert_eq!(
            val(child(body_style, "basedOn")),
            normal.attribute((W, "styleId")).unwrap()
        );
        let fonts = child(child(normal, "rPr"), "rFonts");
        assert_eq!(fonts.attribute((W, "ascii")), Some("Arial"));
        assert_eq!(val(child(child(normal, "rPr"), "sz")), "22");
        let ppr = child(body_style, "pPr");
        assert_eq!(val(child(ppr, "jc")), "right");
        assert_eq!(child(ppr, "spacing").attribute((W, "after")), Some("120"));
        let indent = child(ppr, "ind");
        assert_eq!(indent.attribute((W, "left")), Some("360"));
        assert_eq!(indent.attribute((W, "hanging")), Some("180"));
        assert_eq!(val(child(child(body_style, "rPr"), "color")), "123456");
        child(child(body_style, "rPr"), "u");
        let summary = paragraph_with(
            &doc,
            if full {
                "Complete budget"
            } else {
                "Travel data unavailable"
            },
        );
        assert_eq!(
            val(child(child(summary, "pPr"), "pStyle")),
            body_style.attribute((W, "styleId")).unwrap()
        );

        let table_style = style(&styles, "Budget Grid");
        // Whole-table properties can be expressed directly on the style or in a region.
        let whole_table = table_style.children().find(|n| {
            n.has_tag_name((W, "tblStylePr")) && n.attribute((W, "type")) == Some("wholeTable")
        });
        let whole_bold = if let Some(region) = whole_table {
            region.descendants().any(|n| {
                n.has_tag_name((W, "b"))
                    && !matches!(n.attribute((W, "val")), Some("0" | "false" | "off"))
            })
        } else {
            table_style
                .children()
                .find(|n| n.has_tag_name((W, "rPr")))
                .is_some_and(|rpr| {
                    rpr.children().any(|n| {
                        n.has_tag_name((W, "b"))
                            && !matches!(n.attribute((W, "val")), Some("0" | "false" | "off"))
                    })
                })
        };
        assert!(whole_bold, "whole table must be bold");
        let region = |name| {
            table_style
                .descendants()
                .find(|n| {
                    n.has_tag_name((W, "tblStylePr")) && n.attribute((W, "type")) == Some(name)
                })
                .unwrap_or_else(|| panic!("missing {name} region"))
        };
        let italic = child(child(region("firstRow"), "rPr"), "i");
        assert!(!matches!(
            italic.attribute((W, "val")),
            Some("0" | "false" | "off")
        ));
        assert_eq!(val(child(child(region("firstCol"), "pPr"), "jc")), "right");
        assert_eq!(
            val(child(child(region("nwCell"), "rPr"), "color")),
            "123456"
        );
        let table = doc
            .descendants()
            .find(|n| n.has_tag_name((W, "tbl")))
            .unwrap();
        let table_props = child(table, "tblPr");
        assert_eq!(
            val(child(table_props, "tblStyle")),
            table_style.attribute((W, "styleId")).unwrap()
        );
        assert_eq!(
            child(table_props, "tblLayout").attribute((W, "type")),
            Some("fixed")
        );
        let look = child(table_props, "tblLook");
        assert_eq!(look.attribute((W, "firstRow")), Some("1"));
        assert_eq!(look.attribute((W, "firstColumn")), Some("1"));
        for side in ["top", "right", "bottom", "left", "insideH", "insideV"] {
            let table_border = child(child(table_props, "tblBorders"), side);
            assert_eq!(val(table_border), "single");
            assert_eq!(table_border.attribute((W, "sz")), Some("12"));
            assert_eq!(table_border.attribute((W, "color")), Some("123456"));
        }
        let grid: Vec<_> = child(table, "tblGrid")
            .children()
            .filter(|n| n.has_tag_name((W, "gridCol")))
            .map(|n| n.attribute((W, "w")).unwrap().to_owned())
            .collect();
        assert_eq!(grid, ["1800", "2400", "1800"]);
        let rows: Vec<_> = table
            .children()
            .filter(|n| n.has_tag_name((W, "tr")))
            .collect();
        assert_eq!(rows.len(), if full { 3 } else { 2 });
        let header_cells: Vec<_> = rows[0]
            .children()
            .filter(|n| n.has_tag_name((W, "tc")))
            .collect();
        assert_eq!(header_cells.len(), 2);
        let first_props = child(header_cells[0], "tcPr");
        assert_eq!(val(child(first_props, "gridSpan")), "2");
        assert_eq!(
            child(first_props, "shd").attribute((W, "fill")),
            Some("DDEEFF")
        );
        for (index, row) in rows.iter().skip(1).enumerate() {
            let cells: Vec<_> = row
                .children()
                .filter(|n| n.has_tag_name((W, "tc")))
                .collect();
            assert_eq!(cells.len(), 3);
            let props = child(cells[0], "tcPr");
            let merge = child(props, "vMerge");
            assert!(if index == 0 {
                merge.attribute((W, "val")) == Some("restart")
            } else {
                matches!(merge.attribute((W, "val")), None | Some("continue"))
            });
            assert_eq!(val(child(props, "vAlign")), "center");
            let border = child(child(props, "tcBorders"), "top");
            assert_eq!(border.attribute((W, "sz")), Some("12"));
            assert_eq!(border.attribute((W, "color")), Some("123456"));
            let expected = if full && index == 0 {
                "Travel"
            } else {
                "Catering"
            };
            assert!(
                cells[1]
                    .descendants()
                    .any(|n| n.has_tag_name((W, "t")) && n.text() == Some(expected))
            );
        }
        check_comment(
            paragraph_with(&doc, "$300"),
            &comments,
            "Estimate pending",
            Some("$300"),
        );

        let drawing = doc
            .descendants()
            .find(|n| n.has_tag_name((WP, "inline")))
            .unwrap();
        let extent = drawing
            .descendants()
            .find(|n| n.has_tag_name((WP, "extent")))
            .unwrap();
        assert_eq!(extent.attribute("cx"), Some("914400"));
        assert_eq!(extent.attribute("cy"), Some("457200"));
        let properties = drawing
            .descendants()
            .find(|n| n.has_tag_name((WP, "docPr")))
            .unwrap();
        assert_eq!(properties.attribute("title"), Some("Budget chart"));
        assert_eq!(properties.attribute("descr"), Some("Meeting budget chart"));
        let blip = drawing
            .descendants()
            .find(|n| n.has_tag_name((A, "blip")))
            .unwrap();
        let image_path = relationship(
            &mut zip,
            &main,
            "image",
            Some(blip.attribute((R, "embed")).expect("image relationship ID")),
        );
        assert_eq!(part(&mut zip, &image_path), PNG);
    }
}
