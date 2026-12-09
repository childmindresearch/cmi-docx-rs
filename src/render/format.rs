use std::collections::HashMap;

use super::*;

pub(super) fn alignment(value: Alignment) -> &'static str {
    match value {
        Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
        Alignment::Justify => "both",
    }
}

pub(super) fn rgb([r, g, b]: [u8; 3]) -> String {
    format!("{r:02X}{g:02X}{b:02X}")
}

fn toggle(value: bool) -> u8 {
    u8::from(value)
}

pub(super) fn run_properties(out: &mut String, format: &RunFormat) {
    if *format == RunFormat::default() {
        return;
    }
    out.push_str("<w:rPr>");
    if let Some(font) = &format.font {
        let font = escape(font);
        write!(out, "<w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:eastAsia=\"{font}\" w:cs=\"{font}\"/>").unwrap();
    }
    if let Some(bold) = format.bold {
        write!(
            out,
            "<w:b w:val=\"{}\"/><w:bCs w:val=\"{}\"/>",
            toggle(bold),
            toggle(bold)
        )
        .unwrap();
    }
    if let Some(italic) = format.italic {
        write!(
            out,
            "<w:i w:val=\"{}\"/><w:iCs w:val=\"{}\"/>",
            toggle(italic),
            toggle(italic)
        )
        .unwrap();
    }
    if let Some(color) = format.color {
        write!(out, "<w:color w:val=\"{}\"/>", rgb(color)).unwrap();
    }
    if let Some(size) = format.size_half_points {
        write!(out, "<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>").unwrap();
    }
    if let Some(underline) = format.underline {
        let value = if underline { "single" } else { "none" };
        write!(out, "<w:u w:val=\"{value}\"/>").unwrap();
    }
    if let Some(superscript) = format.superscript {
        let value = if superscript {
            "superscript"
        } else {
            "baseline"
        };
        write!(out, "<w:vertAlign w:val=\"{value}\"/>").unwrap();
    }
    out.push_str("</w:rPr>");
}

pub(super) fn paragraph_properties(
    out: &mut String,
    format: &ParagraphFormat,
    style: Option<&str>,
    section: &str,
) {
    let mut properties = String::new();
    if let Some(style) = style {
        write!(properties, "<w:pStyle w:val=\"{}\"/>", escape(style)).unwrap();
    }
    paragraph_values(&mut properties, format);
    properties.push_str(section);
    if !properties.is_empty() {
        write!(out, "<w:pPr>{properties}</w:pPr>").unwrap();
    }
}

fn paragraph_values(out: &mut String, format: &ParagraphFormat) {
    if let Some(page_break) = format.page_break_before {
        write!(out, "<w:pageBreakBefore w:val=\"{}\"/>", toggle(page_break)).unwrap();
    }
    if let Some(after) = format.space_after_twips {
        write!(out, "<w:spacing w:after=\"{after}\"/>").unwrap();
    }
    if format.left_indent_twips.is_some() || format.first_line_indent_twips.is_some() {
        out.push_str("<w:ind");
        if let Some(left) = format.left_indent_twips {
            write!(out, " w:left=\"{left}\"").unwrap();
        }
        if let Some(first_line) = format.first_line_indent_twips {
            let attribute = if first_line < 0 {
                "hanging"
            } else {
                "firstLine"
            };
            write!(out, " w:{attribute}=\"{}\"", first_line.unsigned_abs()).unwrap();
        }
        out.push_str("/>");
    }
    if let Some(value) = format.alignment {
        write!(out, "<w:jc w:val=\"{}\"/>", alignment(value)).unwrap();
    }
}

#[derive(Default)]
pub(super) struct Styles {
    pub(super) paragraphs: HashMap<String, String>,
    pub(super) tables: HashMap<String, String>,
}

impl Styles {
    pub(super) fn new(declared: &[Style]) -> Result<Self> {
        let mut styles = Self::builtins();
        let mut ids: HashSet<_> = styles
            .paragraphs
            .values()
            .chain(styles.tables.values())
            .map(|id| style_key(id))
            .collect();
        let mut seen = HashSet::new();
        for style in declared {
            let (key, map) = match style {
                Style::Paragraph(style) => (&style.name, &mut styles.paragraphs),
                Style::Table(style) => (&style.name, &mut styles.tables),
            };
            let key = style_key(key);
            if key.trim().is_empty()
                || !seen.insert((matches!(style, Style::Table(_)), key.clone()))
            {
                return Err(Error::message(format!(
                    "empty or duplicate style name: {key:?}"
                )));
            }
            map.entry(key).or_insert_with(|| {
                let base: String = style_name(style)
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if ids.insert(style_key(&base)) {
                    base
                } else {
                    (2..)
                        .map(|suffix| format!("{base}{suffix}"))
                        .find(|id| ids.insert(style_key(id)))
                        .expect("available style ID")
                }
            });
        }
        Ok(styles)
    }

    fn builtins() -> Self {
        let mut styles = Self::default();
        for builtin in Builtin::all() {
            let map = if builtin.is_table() {
                &mut styles.tables
            } else {
                &mut styles.paragraphs
            };
            map.insert(style_key(&builtin.name()), builtin.id());
        }
        styles
    }

    pub(super) fn paragraph_id(&self, format: &ParagraphFormat) -> Result<Option<String>> {
        Ok(paragraph_style(format)?.map(|style| style_id(&self.paragraphs, &style)))
    }

    pub(super) fn table_id(&self, style: &str) -> String {
        style_id(&self.tables, style)
    }

    pub(super) fn write(
        &self,
        package: &mut Package,
        main: &str,
        declared: &[Style],
    ) -> Result<()> {
        const PART: &str = "word/styles.xml";
        let mut xml = String::from(concat!(
            "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\"/>",
            "<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault></w:docDefaults>",
        ));
        let custom = |table, name: &str| {
            declared.iter().any(|style| {
                matches!(style, Style::Table(_)) == table && style_key(style_name(style)) == name
            })
        };
        for builtin in Builtin::all() {
            if !custom(builtin.is_table(), &style_key(&builtin.name())) {
                let base = builtin.base().map(Builtin::id);
                builtin.write(
                    &mut xml,
                    &builtin.id(),
                    base.as_deref(),
                    base.is_none(),
                    false,
                );
            }
        }
        for style in declared {
            match style {
                Style::Paragraph(style) => self.write_paragraph(&mut xml, style)?,
                Style::Table(style) => self.write_table(&mut xml, style),
            }
        }
        set_xml(package, PART, word_part("styles", &xml))?;
        package.ensure_override(PART, &format!("{MIME}.styles+xml"))?;
        package.add_relationship(main, &relationship("styles"), "styles.xml")?;
        Ok(())
    }

    fn write_paragraph(&self, out: &mut String, style: &ParagraphStyle) -> Result<()> {
        let name = escape(&style.name);
        let id = style_id(&self.paragraphs, &style.name);
        let default = if id == "Normal" {
            " w:default=\"1\""
        } else {
            ""
        };
        let heading = id
            .strip_prefix("Heading")
            .and_then(|level| level.parse::<u8>().ok())
            .filter(|level| (1..=9).contains(level));
        write!(
            out,
            "<w:style w:type=\"paragraph\" w:styleId=\"{}\"{default}><w:name w:val=\"{name}\"/>",
            escape(&id)
        )
        .unwrap();
        let base = style.based_on.as_deref().or(if heading.is_some() {
            Some("Normal")
        } else {
            None
        });
        if let Some(base) = base {
            let base_id = style_id(&self.paragraphs, base);
            if base_id == id {
                return Err(Error::message(format!(
                    "style {id} cannot inherit from itself"
                )));
            }
            write!(out, "<w:basedOn w:val=\"{}\"/>", escape(&base_id)).unwrap();
        }
        if id == "Normal" || heading.is_some() {
            out.push_str("<w:qFormat/>");
        }
        let mut ppr = String::new();
        paragraph_values(&mut ppr, &style.paragraph);
        if let Some(level) = heading {
            write!(ppr, "<w:outlineLvl w:val=\"{}\"/>", level - 1).unwrap();
        }
        if !ppr.is_empty() {
            write!(out, "<w:pPr>{ppr}</w:pPr>").unwrap();
        }
        run_properties(out, &style.run);
        out.push_str("</w:style>");
        Ok(())
    }

    fn write_table(&self, out: &mut String, style: &TableStyle) {
        let id = self.table_id(&style.name);
        let default = if id == "TableNormal" {
            " w:default=\"1\""
        } else {
            ""
        };
        write!(
            out,
            "<w:style w:type=\"table\" w:styleId=\"{}\"{default}><w:name w:val=\"{}\"/>",
            escape(&id),
            escape(&style.name)
        )
        .unwrap();
        if id != "TableNormal" {
            out.push_str("<w:basedOn w:val=\"TableNormal\"/>");
        }
        region(out, &style.whole_table);
        for (name, format) in [
            ("firstRow", &style.first_row),
            ("firstCol", &style.first_column),
            ("nwCell", &style.top_left_cell),
        ] {
            if *format != TableRegionFormat::default() {
                write!(out, "<w:tblStylePr w:type=\"{name}\">").unwrap();
                region(out, format);
                out.push_str("</w:tblStylePr>");
            }
        }
        out.push_str("</w:style>");
    }
}

fn style_name(style: &Style) -> &str {
    match style {
        Style::Paragraph(style) => &style.name,
        Style::Table(style) => &style.name,
    }
}

pub(super) fn style_key(name: &str) -> String {
    name.to_lowercase()
}

pub(super) fn paragraph_style(format: &ParagraphFormat) -> Result<Option<String>> {
    if let Some(style) = &format.style {
        return Ok(Some(style.clone()));
    }
    match format.heading {
        None => Ok(None),
        Some(level @ 1..=9) => Ok(Some(Builtin::Heading(level).name())),
        Some(level) => Err(Error::message(format!(
            "heading level must be 1–9, got {level}"
        ))),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Builtin {
    Normal,
    Heading(u8),
    TableNormal,
    TableGrid,
}

impl Builtin {
    fn all() -> impl Iterator<Item = Self> {
        [Self::Normal]
            .into_iter()
            .chain((1..=9).map(Self::Heading))
            .chain([Self::TableNormal, Self::TableGrid])
    }

    pub(super) fn find(table: bool, key: &str) -> Option<Self> {
        Self::all().find(|style| {
            style.is_table() == table
                && (style_key(&style.name()) == key || style_key(&style.id()) == key)
        })
    }

    pub(super) fn name(self) -> String {
        match self {
            Self::Normal => "Normal".into(),
            Self::Heading(level) => format!("Heading {level}"),
            Self::TableNormal => "Normal Table".into(),
            Self::TableGrid => "Table Grid".into(),
        }
    }

    pub(super) fn id(self) -> String {
        match self {
            Self::Normal => "Normal".into(),
            Self::Heading(level) => format!("Heading{level}"),
            Self::TableNormal => "TableNormal".into(),
            Self::TableGrid => "TableGrid".into(),
        }
    }

    pub(super) fn is_table(self) -> bool {
        matches!(self, Self::TableNormal | Self::TableGrid)
    }

    pub(super) fn base(self) -> Option<Self> {
        match self {
            Self::Heading(_) => Some(Self::Normal),
            Self::TableGrid => Some(Self::TableNormal),
            _ => None,
        }
    }

    pub(super) fn write(
        self,
        xml: &mut String,
        id: &str,
        base: Option<&str>,
        default: bool,
        standalone: bool,
    ) {
        let kind = if self.is_table() {
            "table"
        } else {
            "paragraph"
        };
        let ns = if standalone {
            format!(" xmlns:w=\"{W}\"")
        } else {
            String::new()
        };
        let default = if default { " w:default=\"1\"" } else { "" };
        write!(
            xml,
            "<w:style{ns} w:type=\"{kind}\" w:styleId=\"{}\"{default}><w:name w:val=\"{}\"/>",
            escape(id),
            self.name()
        )
        .unwrap();
        if let Some(base) = base {
            write!(xml, "<w:basedOn w:val=\"{}\"/>", escape(base)).unwrap();
        }
        if !self.is_table() {
            xml.push_str("<w:qFormat/>");
        }
        if let Self::Heading(level) = self {
            write!(
                xml,
                "<w:pPr><w:outlineLvl w:val=\"{}\"/></w:pPr>",
                level - 1
            )
            .unwrap();
            run_properties(
                xml,
                &RunFormat {
                    size_half_points: Some(match level {
                        1 => 32,
                        2 => 26,
                        _ => 22,
                    }),
                    ..Default::default()
                },
            );
        }
        if matches!(self, Self::TableGrid) {
            xml.push_str("<w:tblPr><w:tblBorders>");
            for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                write!(
                    xml,
                    "<w:{side} w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>"
                )
                .unwrap();
            }
            xml.push_str("</w:tblBorders></w:tblPr>");
        }
        xml.push_str("</w:style>");
    }
}

fn style_id(map: &HashMap<String, String>, name: &str) -> String {
    let key = style_key(name);
    map.get(&key)
        .or_else(|| map.values().find(|id| style_key(id) == key))
        .map_or_else(|| name.to_owned(), Clone::clone)
}

fn region(out: &mut String, format: &TableRegionFormat) {
    paragraph_properties(
        out,
        &ParagraphFormat {
            alignment: format.alignment,
            ..Default::default()
        },
        None,
        "",
    );
    run_properties(out, &format.run);
}
