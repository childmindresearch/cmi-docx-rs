use super::*;
use crate::model::VerticalMerge;

#[derive(Clone, Debug)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    Opaque(Opaque),
}

/// An unsupported block preserved verbatim, without traversal or editing.
#[derive(Clone, Debug)]
pub struct Opaque {
    pub namespace: Option<String>,
    pub name: String,
    pub xml: String,
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    pub handle: ParagraphHandle,
    pub text: String,
    pub style: Option<String>,
    pub runs: Vec<Run>,
    /// Native review anchors in order, indexed in Unicode scalar values from `text`.
    pub comment_anchors: Vec<CommentAnchor>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommentAnchorKind {
    Start,
    End,
    Reference,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommentAnchor {
    pub id: String,
    pub offset: usize,
    pub kind: CommentAnchorKind,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    /// Direct RGB only; theme and inherited colors are not resolved.
    pub color: Option<[u8; 3]>,
    pub superscript: bool,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub style: Option<String>,
    pub column_widths_twips: Vec<Option<u32>>,
    pub rows: Vec<Row>,
    pub xml: String,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub grid_before: Option<u32>,
    pub grid_after: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub grid_span: u32,
    pub vertical_merge: Option<VerticalMerge>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub struct Comment {
    pub id: String,
    pub author: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct StyleDefinition {
    pub id: String,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub based_on: Option<String>,
    pub xml: String,
}

#[derive(Clone, Debug)]
pub struct Section {
    /// Effective default parts after following links to previous sections.
    pub default_header: Option<String>,
    pub default_footer: Option<String>,
    pub width_twips: Option<u32>,
    pub height_twips: Option<u32>,
    pub orientation: Option<String>,
    pub start: Option<String>,
    pub xml: Option<String>,
}

impl Docx {
    pub fn sections(&self) -> Result<Vec<Section>> {
        let xml = self.package.text(&self.main)?;
        let tree = parse(xml)?;
        let root = body(&tree)?;
        let relationships = self.package.relationships(&self.main)?;
        let mut header = None;
        let mut footer = None;
        let mut sections = Vec::new();
        let mut final_section = false;
        for node in elements(root) {
            let properties = if is_w(node, "sectPr") {
                final_section = true;
                Some(node)
            } else if is_w(node, "p") {
                child(node, "pPr").and_then(|p| child(p, "sectPr"))
            } else {
                None
            };
            let Some(properties) = properties else {
                continue;
            };
            for reference in elements(properties) {
                let (kind, target) = if is_w(reference, "headerReference") {
                    ("header", &mut header)
                } else if is_w(reference, "footerReference") {
                    ("footer", &mut footer)
                } else {
                    continue;
                };
                if attr(reference, "type") != Some("default") {
                    continue;
                }
                let id = reference
                    .attribute((REL, "id"))
                    .or_else(|| reference.attribute((STRICT_REL, "id")))
                    .ok_or_else(|| Error::message("missing section relationship ID"))?;
                let relationship = relationships
                    .iter()
                    .find(|rel| rel.id == id && relationship_kind(&rel.kind, kind) && !rel.external)
                    .ok_or_else(|| {
                        Error::message(format!("missing internal {kind} relationship {id}"))
                    })?;
                *target = Some(resolve_target(&self.main, &relationship.target)?);
            }
            sections.push(section(Some(properties), xml, &header, &footer));
        }
        if !final_section {
            sections.push(section(None, xml, &header, &footer));
        }
        Ok(sections)
    }

    pub fn default_header_blocks(&self, section: usize) -> Result<Option<Vec<Block>>> {
        self.section_blocks(section, true)
    }

    pub fn default_footer_blocks(&self, section: usize) -> Result<Option<Vec<Block>>> {
        self.section_blocks(section, false)
    }

    pub fn default_header_paragraphs(&self, section: usize) -> Result<Option<Vec<Paragraph>>> {
        Ok(self.default_header_blocks(section)?.map(only_paragraphs))
    }

    pub fn default_footer_paragraphs(&self, section: usize) -> Result<Option<Vec<Paragraph>>> {
        Ok(self.default_footer_blocks(section)?.map(only_paragraphs))
    }

    pub fn comments(&self) -> Result<Vec<Comment>> {
        let Some(part) = self.related_part("comments")? else {
            return Ok(Vec::new());
        };
        let tree = parse(self.package.text(&part)?)?;
        let root = tree.root_element();
        if !is_w(root, "comments") {
            return Err(Error::message("expected Word comments root"));
        }
        Ok(elements(root)
            .filter(|node| is_w(*node, "comment"))
            .filter_map(|node| {
                Some(Comment {
                    id: attr(node, "id")?.to_owned(),
                    author: attr(node, "author").map(str::to_owned),
                    text: node
                        .descendants()
                        .filter(|p| is_w(*p, "p"))
                        .map(|p| paragraph_text(p).0)
                        .collect::<Vec<_>>()
                        .join("\n"),
                })
            })
            .collect())
    }

    pub fn styles(&self) -> Result<Vec<StyleDefinition>> {
        let Some(part) = self.related_part("styles")? else {
            return Ok(Vec::new());
        };
        let xml = self.package.text(&part)?;
        let tree = parse(xml)?;
        let root = tree.root_element();
        if !is_w(root, "styles") {
            return Err(Error::message("expected Word styles root"));
        }
        Ok(elements(root)
            .filter(|node| is_w(*node, "style"))
            .filter_map(|node| {
                Some(StyleDefinition {
                    id: attr(node, "styleId")?.to_owned(),
                    kind: attr(node, "type").map(str::to_owned),
                    name: value(node, "name"),
                    based_on: value(node, "basedOn"),
                    xml: xml[node.range()].to_owned(),
                })
            })
            .collect())
    }

    fn section_blocks(&self, section: usize, header: bool) -> Result<Option<Vec<Block>>> {
        let section = self
            .sections()?
            .into_iter()
            .nth(section)
            .ok_or_else(|| Error::message("section index out of range"))?;
        let Some(part) = (if header {
            section.default_header
        } else {
            section.default_footer
        }) else {
            return Ok(None);
        };
        let xml = self.package.text(&part)?;
        let tree = parse(xml)?;
        let root = tree.root_element();
        if !is_w(root, if header { "hdr" } else { "ftr" }) {
            return Err(Error::message("expected Word header or footer root"));
        }
        Ok(Some(blocks(self, &part, xml, root)))
    }

    fn related_part(&self, kind: &str) -> Result<Option<String>> {
        let mut parts = self
            .package
            .relationships(&self.main)?
            .into_iter()
            .filter(|rel| relationship_kind(&rel.kind, kind));
        let Some(rel) = parts.next() else {
            return Ok(None);
        };
        if parts.next().is_some() || rel.external {
            return Err(Error::message(format!("invalid {kind} relationship")));
        }
        Ok(Some(resolve_target(&self.main, &rel.target)?))
    }
}

fn relationship_kind(uri: &str, kind: &str) -> bool {
    uri.rsplit_once('/')
        .is_some_and(|(ns, local)| matches!(ns, REL | STRICT_REL) && local == kind)
}

fn section(
    properties: Option<Node<'_, '_>>,
    xml: &str,
    header: &Option<String>,
    footer: &Option<String>,
) -> Section {
    let size = properties.and_then(|p| child(p, "pgSz"));
    Section {
        default_header: header.clone(),
        default_footer: footer.clone(),
        width_twips: size.and_then(|n| number(n, "w")),
        height_twips: size.and_then(|n| number(n, "h")),
        orientation: size.and_then(|n| attr(n, "orient")).map(str::to_owned),
        start: properties.and_then(|p| value(p, "type")),
        xml: properties.map(|p| xml[p.range()].to_owned()),
    }
}

fn only_paragraphs(blocks: Vec<Block>) -> Vec<Paragraph> {
    blocks
        .into_iter()
        .filter_map(|block| match block {
            Block::Paragraph(p) => Some(p),
            _ => None,
        })
        .collect()
}

pub(super) fn blocks(doc: &Docx, part: &str, xml: &str, root: Node<'_, '_>) -> Vec<Block> {
    elements(root)
        .filter_map(|node| {
            let block = if is_w(node, "p") {
                Block::Paragraph(paragraph(doc, part, node))
            } else if is_w(node, "tbl") {
                Block::Table(table(doc, part, xml, node))
            } else if is_w(node, "sectPr") || is_w(node, "tcPr") {
                return None;
            } else {
                Block::Opaque(Opaque {
                    namespace: node.tag_name().namespace().map(str::to_owned),
                    name: node.tag_name().name().to_owned(),
                    xml: xml[node.range()].to_owned(),
                })
            };
            Some(block)
        })
        .collect()
}

fn value(node: Node<'_, '_>, property: &str) -> Option<String> {
    child(node, property)
        .and_then(|node| attr(node, "val"))
        .map(str::to_owned)
}

fn number(node: Node<'_, '_>, attribute: &str) -> Option<u32> {
    attr(node, attribute)?.parse().ok()
}

fn table(doc: &Docx, part: &str, xml: &str, node: Node<'_, '_>) -> Table {
    Table {
        style: child(node, "tblPr").and_then(|props| value(props, "tblStyle")),
        column_widths_twips: child(node, "tblGrid")
            .into_iter()
            .flat_map(elements)
            .filter(|col| is_w(*col, "gridCol"))
            .map(|col| number(col, "w"))
            .collect(),
        rows: elements(node)
            .filter(|row| is_w(*row, "tr"))
            .map(|row| {
                let props = child(row, "trPr");
                Row {
                    grid_before: props
                        .and_then(|p| value(p, "gridBefore"))
                        .and_then(|v| v.parse().ok()),
                    grid_after: props
                        .and_then(|p| value(p, "gridAfter"))
                        .and_then(|v| v.parse().ok()),
                    cells: elements(row)
                        .filter(|cell| is_w(*cell, "tc"))
                        .map(|cell| {
                            let props = child(cell, "tcPr");
                            Cell {
                                grid_span: props
                                    .and_then(|p| value(p, "gridSpan"))
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(1),
                                vertical_merge: props.and_then(|p| child(p, "vMerge")).and_then(
                                    |merge| match attr(merge, "val") {
                                        Some("restart") => Some(VerticalMerge::Restart),
                                        None | Some("continue") => Some(VerticalMerge::Continue),
                                        _ => None,
                                    },
                                ),
                                blocks: blocks(doc, part, xml, cell),
                            }
                        })
                        .collect(),
                }
            })
            .collect(),
        xml: xml[node.range()].to_owned(),
    }
}

pub(super) fn paragraph(doc: &Docx, part: &str, node: Node<'_, '_>) -> Paragraph {
    let (text, runs, comment_anchors) = paragraph_text(node);
    Paragraph {
        handle: doc.handle(part, node),
        text,
        style: child(node, "pPr").and_then(|props| value(props, "pStyle")),
        runs,
        comment_anchors,
    }
}

// Descend only into hyperlinks as their text is inspectable; tracked changes,
// fields, alternate content and other wrappers are opaque.
fn paragraph_text(node: Node<'_, '_>) -> (String, Vec<Run>, Vec<CommentAnchor>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut anchors = Vec::new();
    let mut offset = 0;
    for child in elements(node).flat_map(|node| {
        if is_w(node, "hyperlink") {
            elements(node).collect()
        } else {
            vec![node]
        }
    }) {
        if is_w(child, "r") {
            let mut run = run_format(child);
            for inline in elements(child) {
                if let Some(value) = inline_text(inline) {
                    offset += value.chars().count();
                    run.text.push_str(&value);
                } else if is_w(inline, "commentReference") {
                    push_anchor(&mut anchors, inline, offset, CommentAnchorKind::Reference);
                }
            }
            text.push_str(&run.text);
            runs.push(run);
        } else if is_w(child, "commentRangeStart") {
            push_anchor(&mut anchors, child, offset, CommentAnchorKind::Start);
        } else if is_w(child, "commentRangeEnd") {
            push_anchor(&mut anchors, child, offset, CommentAnchorKind::End);
        }
    }
    (text, runs, anchors)
}

fn push_anchor(
    anchors: &mut Vec<CommentAnchor>,
    node: Node<'_, '_>,
    offset: usize,
    kind: CommentAnchorKind,
) {
    if let Some(id) = attr(node, "id") {
        anchors.push(CommentAnchor {
            id: id.to_owned(),
            offset,
            kind,
        });
    }
}

fn run_format(run: Node<'_, '_>) -> Run {
    let props = child(run, "rPr");
    let color = props.and_then(|p| value(p, "color")).and_then(|rgb| {
        if rgb.len() != 6 || !rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some([
            u8::from_str_radix(&rgb[0..2], 16).ok()?,
            u8::from_str_radix(&rgb[2..4], 16).ok()?,
            u8::from_str_radix(&rgb[4..6], 16).ok()?,
        ])
    });
    Run {
        text: String::new(),
        color,
        superscript: props.and_then(|p| value(p, "vertAlign")).as_deref() == Some("superscript"),
    }
}

pub(super) fn inline_text<'a>(node: Node<'a, '_>) -> Option<std::borrow::Cow<'a, str>> {
    if is_w(node, "t") {
        if !node.has_children()
            || node.first_child() == node.last_child()
                && node.first_child().is_some_and(|child| child.is_text())
        {
            return Some(node.text().unwrap_or_default().into());
        }
        return Some(
            node.children()
                .filter_map(|n| if n.is_text() { n.text() } else { None })
                .collect::<String>()
                .into(),
        );
    }
    if is_w(node, "tab") || is_w(node, "ptab") {
        return Some("\t".into());
    }
    if is_w(node, "cr")
        || is_w(node, "br") && matches!(attr(node, "type"), None | Some("textWrapping"))
    {
        return Some("\n".into());
    }
    if is_w(node, "noBreakHyphen") {
        return Some("-".into());
    }
    None
}
