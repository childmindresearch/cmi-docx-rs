//! Resolved, executor-independent Word content. Length units are explicit in field names.

/// A document whose deferred content has finished resolving.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub title: Option<String>,
    pub creator: Option<String>,
    pub comment_author: Option<String>,
    pub styles: Vec<Style>,
    pub sections: Vec<SectionData>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionData {
    pub properties: SectionProperties,
    /// `None` inherits the previous section's header (footer, respectively).
    pub header: Option<Vec<BlockData>>,
    pub footer: Option<Vec<BlockData>>,
    pub blocks: Vec<BlockData>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionProperties {
    pub orientation: Option<Orientation>,
    pub start: Option<SectionStart>,
    pub margins: Margins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionStart {
    NextPage,
    Continuous,
}

/// Margins in twips (1,440 per inch); `None` leaves a side unspecified.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Margins {
    pub top: Option<u32>,
    pub right: Option<u32>,
    pub bottom: Option<u32>,
    pub left: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockData {
    Paragraph(ParagraphData),
    Table(TableData),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParagraphData {
    pub format: ParagraphFormat,
    pub comment: Option<String>,
    pub inlines: Vec<InlineData>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParagraphFormat {
    pub style: Option<String>,
    pub heading: Option<u8>,
    pub alignment: Option<Alignment>,
    pub page_break_before: Option<bool>,
    pub space_after_twips: Option<u32>,
    pub left_indent_twips: Option<i32>,
    /// Negative values are hanging indents.
    pub first_line_indent_twips: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InlineData {
    Text(RunData),
    Image(Image),
    PageBreak,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunData {
    pub text: String,
    pub format: RunFormat,
    pub comment: Option<String>,
}

/// Absent fields inherit formatting. In a text edit they leave the existing property alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunFormat {
    pub font: Option<String>,
    pub size_half_points: Option<u32>,
    pub color: Option<[u8; 3]>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub superscript: Option<bool>,
}

/// Inline PNG. A single supplied dimension scales the image proportionally.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub png: Vec<u8>,
    pub width_emu: Option<u64>,
    pub height_emu: Option<u64>,
    pub title: Option<String>,
    pub description: Option<String>,
}

impl Image {
    pub fn png(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            png: bytes.into(),
            width_emu: None,
            height_emu: None,
            title: None,
            description: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableData {
    pub format: TableFormat,
    pub rows: Vec<Vec<CellData>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableFormat {
    pub style: Option<String>,
    pub column_widths_twips: Vec<u32>,
    pub borders: Vec<Border>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellData {
    pub format: CellFormat,
    pub blocks: Vec<BlockData>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellFormat {
    pub grid_span: Option<u32>,
    pub vertical_merge: Option<VerticalMerge>,
    pub vertical_alignment: Option<VerticalAlignment>,
    pub shading: Option<[u8; 3]>,
    pub borders: Vec<Border>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalMerge {
    /// Start a new group, even when the previous row merged the same columns.
    Restart,
    /// Extend the preceding visible row's merge for this column span.
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAlignment {
    Top,
    Center,
    Bottom,
}

/// A single solid border with optional explicit weight and color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Border {
    pub side: BorderSide,
    pub size_eighth_points: Option<u32>,
    pub color: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderSide {
    Top,
    Right,
    Bottom,
    Left,
    InsideHorizontal,
    InsideVertical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Style {
    Paragraph(ParagraphStyle),
    Table(TableStyle),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParagraphStyle {
    pub name: String,
    pub based_on: Option<String>,
    pub paragraph: ParagraphFormat,
    pub run: RunFormat,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableStyle {
    pub name: String,
    pub whole_table: TableRegionFormat,
    pub first_row: TableRegionFormat,
    pub first_column: TableRegionFormat,
    pub top_left_cell: TableRegionFormat,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableRegionFormat {
    /// Paragraph alignment inside matching cells.
    pub alignment: Option<Alignment>,
    pub run: RunFormat,
}
