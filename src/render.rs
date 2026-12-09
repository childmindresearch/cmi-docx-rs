//! WordprocessingML serialization for new documents and inserted blocks.

mod assets;
mod format;
mod import_styles;
mod table;

use std::{collections::HashSet, fmt::Write};

use crate::{Error, Result, model::*, package::Package};
use assets::Assets;
use format::{Styles, paragraph_properties, run_properties};

const MAIN: &str = "word/document.xml";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MIME: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

pub(crate) fn render(content: &Content) -> Result<Package> {
    let mut package = Package::default();
    package.add_relationship("", &relationship("officeDocument"), MAIN)?;
    package.ensure_override(MAIN, &format!("{MIME}.document.main+xml"))?;
    core_properties(&mut package, content)?;

    let styles = Styles::new(&content.styles)?;
    styles.write(&mut package, MAIN, &content.styles)?;
    let mut writer = Renderer {
        assets: Assets::new(&mut package, MAIN, content.comment_author.as_deref())?,
        styles,
        standalone: false,
    };
    let mut body = String::new();
    if content.sections.is_empty() {
        body.push_str(&section_properties(&SectionData::default(), None, None));
    }
    for (index, section) in content.sections.iter().enumerate() {
        let header = writer.header_footer(section.header.as_deref(), "header", "hdr")?;
        let footer = writer.header_footer(section.footer.as_deref(), "footer", "ftr")?;
        let properties = section_properties(section, header.as_deref(), footer.as_deref());
        if index + 1 == content.sections.len() {
            writer.blocks(&mut body, MAIN, &section.blocks)?;
            body.push_str(&properties);
        } else if let Some((BlockData::Paragraph(last), preceding)) = section.blocks.split_last() {
            writer.blocks(&mut body, MAIN, preceding)?;
            writer.paragraph(&mut body, MAIN, last, &properties)?;
        } else {
            writer.blocks(&mut body, MAIN, &section.blocks)?;
            write!(body, "<w:p><w:pPr>{properties}</w:pPr></w:p>").unwrap();
        }
    }
    writer.assets.finish()?;
    set_xml(
        &mut package,
        MAIN,
        word_part("document", &format!("<w:body>{body}</w:body>")),
    )?;
    Ok(package)
}

pub(crate) fn fragment(
    package: &mut Package,
    main_part: &str,
    blocks: &[BlockData],
    comment_author: Option<&str>,
) -> Result<String> {
    if blocks.is_empty() {
        return Ok(String::new());
    }
    let document = parse(package.text(main_part)?, main_part)?;
    if !document.root_element().has_tag_name((W, "document")) {
        return Err(Error::message(
            "insertion requires a transitional WordprocessingML document",
        ));
    }
    let mut assets = Assets::new(package, main_part, comment_author)?;
    let styles = import_styles::prepare(&mut assets, main_part, blocks)?;
    let mut writer = Renderer {
        styles,
        assets,
        standalone: true,
    };
    let mut xml = String::new();
    writer.blocks(&mut xml, main_part, blocks)?;
    parse(&format!("<fragment>{xml}</fragment>"), "inserted blocks")?;
    writer.assets.finish()?;
    Ok(xml)
}

struct Renderer<'a> {
    assets: Assets<'a>,
    styles: Styles,
    standalone: bool,
}

impl Renderer<'_> {
    fn header_footer(
        &mut self,
        blocks: Option<&[BlockData]>,
        kind: &str,
        tag: &str,
    ) -> Result<Option<String>> {
        let Some(blocks) = blocks else {
            return Ok(None);
        };
        let part = self.assets.fresh_part(MAIN, "", kind, "xml");
        let mut xml = String::new();
        self.blocks(&mut xml, &part, blocks)?;
        if xml.is_empty() {
            xml.push_str("<w:p/>");
        }
        set_xml(self.assets.package, &part, word_part(tag, &xml))?;
        self.assets
            .package
            .ensure_override(&part, &format!("{MIME}.{kind}+xml"))?;
        Ok(Some(self.assets.link(MAIN, kind, &part)?))
    }

    fn blocks(&mut self, out: &mut String, source: &str, blocks: &[BlockData]) -> Result<()> {
        for block in blocks {
            match block {
                BlockData::Paragraph(paragraph) => self.paragraph(out, source, paragraph, "")?,
                BlockData::Table(table) => self.table(out, source, table)?,
            }
        }
        Ok(())
    }

    fn namespaces(&self) -> String {
        if self.standalone {
            word_namespaces()
        } else {
            String::new()
        }
    }

    fn paragraph(
        &mut self,
        out: &mut String,
        source: &str,
        paragraph: &ParagraphData,
        section: &str,
    ) -> Result<()> {
        write!(out, "<w:p{}>", self.namespaces()).unwrap();
        let style = self.styles.paragraph_id(&paragraph.format)?;
        paragraph_properties(out, &paragraph.format, style.as_deref(), section);
        let id = self
            .assets
            .start_comment(out, paragraph.comment.as_deref())?;
        if id.is_some() && paragraph.inlines.is_empty() {
            out.push_str("<w:r/>");
        }
        for inline in &paragraph.inlines {
            match inline {
                InlineData::Text(run) => {
                    let id = self.assets.start_comment(out, run.comment.as_deref())?;
                    out.push_str("<w:r>");
                    run_properties(out, &run.format);
                    text_nodes(out, &run.text);
                    out.push_str("</w:r>");
                    Assets::end_comment(out, id);
                }
                InlineData::Image(image) => self.assets.image(out, source, image)?,
                InlineData::PageBreak => out.push_str("<w:r><w:br w:type=\"page\"/></w:r>"),
            }
        }
        Assets::end_comment(out, id);
        out.push_str("</w:p>");
        Ok(())
    }
}

fn section_properties(section: &SectionData, header: Option<&str>, footer: Option<&str>) -> String {
    let mut xml = String::from("<w:sectPr>");
    for (tag, id) in [("headerReference", header), ("footerReference", footer)] {
        if let Some(id) = id {
            write!(xml, "<w:{tag} w:type=\"default\" r:id=\"{}\"/>", escape(id)).unwrap();
        }
    }
    let start = match section.properties.start.unwrap_or(SectionStart::NextPage) {
        SectionStart::NextPage => "nextPage",
        SectionStart::Continuous => "continuous",
    };
    let (width, height, orientation) = match section
        .properties
        .orientation
        .unwrap_or(Orientation::Portrait)
    {
        Orientation::Portrait => (12240, 15840, "portrait"),
        Orientation::Landscape => (15840, 12240, "landscape"),
    };
    let Margins {
        top,
        right,
        bottom,
        left,
    } = section.properties.margins;
    write!(
        xml,
        concat!(
            "<w:type w:val=\"{}\"/><w:pgSz w:w=\"{}\" w:h=\"{}\" w:orient=\"{}\"/>",
            "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" ",
            "w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>"
        ),
        start,
        width,
        height,
        orientation,
        top.unwrap_or(1440),
        right.unwrap_or(1440),
        bottom.unwrap_or(1440),
        left.unwrap_or(1440),
    )
    .unwrap();
    xml
}

fn core_properties(package: &mut Package, content: &Content) -> Result<()> {
    if content.title.is_none() && content.creator.is_none() {
        return Ok(());
    }
    const PART: &str = "docProps/core.xml";
    let mut xml = String::from(concat!(
        "<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" ",
        "xmlns:dc=\"http://purl.org/dc/elements/1.1/\">",
    ));
    for (tag, value) in [("title", &content.title), ("creator", &content.creator)] {
        if let Some(value) = value {
            write!(xml, "<dc:{tag}>{}</dc:{tag}>", escape(value)).unwrap();
        }
    }
    xml.push_str("</cp:coreProperties>");
    set_xml(package, PART, xml)?;
    package.ensure_override(
        PART,
        "application/vnd.openxmlformats-package.core-properties+xml",
    )?;
    package.add_relationship(
        "",
        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties",
        PART,
    )?;
    Ok(())
}

fn word_namespaces() -> String {
    format!(" xmlns:w=\"{W}\" xmlns:r=\"{OFFICE}\"")
}

fn word_part(tag: &str, inner: &str) -> String {
    format!("<w:{tag}{}>{inner}</w:{tag}>", word_namespaces())
}

fn relationship(kind: &str) -> String {
    format!("{OFFICE}/{kind}")
}

fn escape(value: &str) -> String {
    let mut escaped = String::new();
    for c in value.chars() {
        escaped.push_str(match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&apos;",
            '\r' => "&#13;",
            '\n' => "&#10;",
            '\t' => "&#9;",
            _ => {
                escaped.push(c);
                continue;
            }
        });
    }
    escaped
}

fn text_nodes(out: &mut String, text: &str) {
    let text = text.replace("\r\n", "\n");
    let mut start = 0;
    for (index, c) in text.match_indices(['\n', '\r', '\t']) {
        if index > start {
            write!(
                out,
                "<w:t xml:space=\"preserve\">{}</w:t>",
                escape(&text[start..index])
            )
            .unwrap();
        }
        out.push_str(if c == "\t" { "<w:tab/>" } else { "<w:br/>" });
        start = index + 1;
    }
    if start < text.len() || text.is_empty() {
        write!(
            out,
            "<w:t xml:space=\"preserve\">{}</w:t>",
            escape(&text[start..])
        )
        .unwrap();
    }
}

fn parse<'a>(xml: &'a str, part: &str) -> Result<roxmltree::Document<'a>> {
    roxmltree::Document::parse(xml).map_err(|err| Error::message(format!("{part}: {err}")))
}

fn set_xml(package: &mut Package, part: &str, xml: String) -> Result<()> {
    parse(&xml, part)?;
    package.set(part, xml.into_bytes());
    Ok(())
}

fn append_to_root(xml: &str, root: roxmltree::Node<'_, '_>, children: &str) -> Result<String> {
    let range = root.range();
    let raw = &xml[range.clone()];
    if raw.ends_with("/>") {
        let qname = raw[1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap();
        Ok(format!(
            "{}>{children}</{qname}>{}",
            &xml[..range.end - 2],
            &xml[range.end..]
        ))
    } else {
        let closing = range.start
            + raw
                .rfind("</")
                .ok_or_else(|| Error::message("missing XML root closing tag"))?;
        Ok(format!("{}{children}{}", &xml[..closing], &xml[closing..]))
    }
}

fn allocate_id(used: &mut HashSet<u32>, next: &mut u32) -> Result<u32> {
    while !used.insert(*next) {
        *next = next
            .checked_add(1)
            .ok_or_else(|| Error::message("no free XML identifiers"))?;
    }
    Ok(*next)
}
