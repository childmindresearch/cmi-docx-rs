//! Create a field guide. Pass an output path as the first argument.
use cmi_rs_docx::{
    BlockData, Border, BorderSide, CellData, Content, InlineData, Orientation, ParagraphData,
    ParagraphFormat, ParagraphStyle, Result, RunData, RunFormat, SectionData, SectionProperties,
    SectionStart, Style, TableData, TableFormat, TableRegionFormat, TableStyle,
};

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "field-guide.docx".into());

    let mut header_row: Vec<_> = ["Location", "Observation", "Action"]
        .into_iter()
        .map(cell)
        .collect();
    for cell in &mut header_row {
        cell.format.shading = Some([220, 235, 220]);
    }
    let mut review = cell("Confirm species before publishing");
    if let BlockData::Paragraph(paragraph) = &mut review.blocks[0] {
        paragraph.comment = Some("Check the identification with a local expert.".into());
    }
    let observations = TableData {
        format: TableFormat {
            style: Some("Observation Table".into()),
            column_widths_twips: vec![2400, 4500, 3600],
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
                size_eighth_points: Some(4),
                color: Some([120, 140, 120]),
            })
            .collect(),
        },
        rows: vec![
            header_row,
            vec![cell("Pond edge"), cell("Dragonfly near reeds"), review],
            vec![
                cell("Woodland path"),
                cell("Fresh tracks in soft soil"),
                cell("Photograph without disturbing habitat"),
            ],
        ],
    };
    let landscape = SectionProperties {
        orientation: Some(Orientation::Landscape),
        ..Default::default()
    };

    Content {
        title: Some("Community nature field guide".into()),
        creator: Some("Field team".into()),
        comment_author: Some("Guide reviewer".into()),
        styles: vec![
            Style::Paragraph(ParagraphStyle {
                name: "Guide Heading".into(),
                based_on: Some("Normal".into()),
                run: RunFormat {
                    bold: Some(true),
                    size_half_points: Some(32),
                    color: Some([40, 90, 55]),
                    ..Default::default()
                },
                ..Default::default()
            }),
            Style::Table(TableStyle {
                name: "Observation Table".into(),
                first_row: TableRegionFormat {
                    run: RunFormat {
                        bold: Some(true),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            }),
        ],
        sections: vec![
            SectionData {
                header: Some(vec![paragraph("Community nature field guide", None)]),
                blocks: vec![
                    paragraph("A guide to local observations", Some("Guide Heading")),
                    paragraph("Record what you see, leave habitats undisturbed, and share uncertain identifications for review.", None),
                ],
                ..Default::default()
            },
            SectionData {
                properties: landscape.clone(),
                blocks: vec![
                    paragraph("Observation log", Some("Guide Heading")),
                    BlockData::Table(observations),
                ],
                ..Default::default()
            },
            SectionData {
                properties: SectionProperties {
                    start: Some(SectionStart::Continuous),
                    ..landscape
                },
                blocks: vec![
                    paragraph("After the visit", Some("Guide Heading")),
                    paragraph("Verify records, remove sensitive location details, and share the guide with the team.", None),
                ],
                ..Default::default()
            },
        ],
    }
    .save(path)
}

fn paragraph(text: &str, style: Option<&str>) -> BlockData {
    BlockData::Paragraph(ParagraphData {
        format: ParagraphFormat {
            style: style.map(String::from),
            ..Default::default()
        },
        inlines: vec![InlineData::Text(RunData {
            text: text.into(),
            ..Default::default()
        })],
        ..Default::default()
    })
}

fn cell(text: &str) -> CellData {
    CellData {
        blocks: vec![paragraph(text, None)],
        ..Default::default()
    }
}
