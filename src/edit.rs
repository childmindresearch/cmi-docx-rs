//! Inspect DOCX content and edit supported WordprocessingML without rebuilding the package.

mod inspect;
mod metadata;
mod text;

pub use inspect::{
    Block, Cell, Comment, CommentAnchor, CommentAnchorKind, Opaque, Paragraph, Row, Run, Section,
    StyleDefinition, Table,
};

use std::{collections::BTreeSet, fs, ops::Range, path::Path, sync::Arc};

use roxmltree::{Document, Node};

use crate::{
    Error, Result,
    model::{BlockData, RunFormat},
    package::{Package, resolve_target},
};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT_WORD: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_REL: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";

/// A preserving view of an existing or newly generated Word document.
pub struct Docx {
    package: Package,
    main: String,
    generation: Arc<()>,
}

/// A document-scoped paragraph location. Text edits retain handles; nonempty block
/// insertions invalidate all previously issued handles. A reopened file has new handles.
#[derive(Clone, Debug)]
pub struct ParagraphHandle {
    part: String,
    path: Vec<usize>,
    generation: Arc<()>,
}

impl Docx {
    pub(crate) fn from_package(package: Package) -> Result<Self> {
        let main = package.main_part()?;
        body(&parse(package.text(&main)?)?)?;
        Ok(Self {
            package,
            main,
            generation: Arc::new(()),
        })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_bytes(&fs::read(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Self::from_package(Package::from_bytes(bytes)?)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.package.to_bytes()
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        Ok(fs::write(path, self.to_bytes()?)?)
    }

    /// Read an original package payload, including parts not otherwise understood by this API.
    pub fn part(&self, name: &str) -> Option<&[u8]> {
        self.package.get(name)
    }

    pub fn part_names(&self) -> impl Iterator<Item = &str> {
        self.package.names()
    }

    pub fn main_part_name(&self) -> &str {
        &self.main
    }

    pub fn body_blocks(&self) -> Result<Vec<Block>> {
        let xml = self.package.text(&self.main)?;
        let tree = parse(xml)?;
        Ok(inspect::blocks(self, &self.main, xml, body(&tree)?))
    }

    /// Top-level body paragraphs, excluding paragraphs inside tables and opaque blocks.
    pub fn body_paragraphs(&self) -> Result<Vec<Paragraph>> {
        let tree = parse(self.package.text(&self.main)?)?;
        Ok(elements(body(&tree)?)
            .filter(|node| is_w(*node, "p"))
            .map(|node| inspect::paragraph(self, &self.main, node))
            .collect())
    }

    pub fn find_body_paragraph(
        &self,
        predicate: impl FnMut(&Paragraph) -> bool,
    ) -> Result<Option<Paragraph>> {
        Ok(self.body_paragraphs()?.into_iter().find(predicate))
    }

    pub fn paragraph(&self, handle: &ParagraphHandle) -> Result<Paragraph> {
        self.with_paragraph(handle, |_, node| {
            Ok(inspect::paragraph(self, &handle.part, node))
        })
    }

    /// Replace a half-open range measured in Unicode scalar values, not bytes or UTF-16
    /// units. Replacement inherits the first affected run's formatting, optionally patched.
    pub fn replace_range(
        &mut self,
        handle: &ParagraphHandle,
        range: Range<usize>,
        replacement: &str,
        format: Option<&RunFormat>,
    ) -> Result<()> {
        self.edit_paragraph(handle, |xml, para| {
            text::replace(xml, para, range, replacement, format)
        })
    }

    /// Patch just the selected text, retaining existing formatting of each affected run.
    pub fn style_range(
        &mut self,
        handle: &ParagraphHandle,
        range: Range<usize>,
        format: &RunFormat,
    ) -> Result<()> {
        self.edit_paragraph(handle, |xml, para| text::style(xml, para, range, format))
    }

    /// Patch every nonoverlapping literal match within this paragraph, atomically.
    pub fn style_literal(
        &mut self,
        handle: &ParagraphHandle,
        needle: &str,
        format: &RunFormat,
    ) -> Result<usize> {
        text::check_needle(needle)?;
        let mut count = 0;
        self.edit_paragraph(handle, |xml, para| {
            let (matches, edits) = text::style_literal(xml, para, needle, format)?;
            count = matches;
            Ok(edits)
        })?;
        Ok(count)
    }

    /// Clear supported text without deleting paragraph properties or the paragraph itself.
    pub fn clear_paragraph(&mut self, handle: &ParagraphHandle) -> Result<()> {
        self.set_paragraph_text(handle, "")
    }

    pub fn set_paragraph_text(&mut self, handle: &ParagraphHandle, value: &str) -> Result<()> {
        self.edit_paragraph(handle, |xml, para| text::set(xml, para, value))
    }

    /// Replace nonoverlapping literal matches across body, default headers/footers and
    /// their table cells. Shared parts are visited once; any unsafe match rolls back all edits.
    pub fn replace_literal(&mut self, needle: &str, replacement: &str) -> Result<usize> {
        text::check_needle(needle)?;
        let mut parts = BTreeSet::from([self.main.clone()]);
        for section in self.sections()? {
            parts.extend(section.default_header);
            parts.extend(section.default_footer);
        }
        let mut updates = Vec::new();
        let mut count = 0;
        for part in parts {
            let xml = self.package.text(&part)?;
            let tree = parse(xml)?;
            let root = if part == self.main {
                body(&tree)?
            } else {
                let root = tree.root_element();
                if !is_w(root, "hdr") && !is_w(root, "ftr") {
                    return Err(Error::message("expected Word header or footer root"));
                }
                root
            };
            let mut edits = Vec::new();
            text::replace_in_blocks(xml, root, needle, replacement, &mut count, &mut edits)?;
            if !edits.is_empty() {
                updates.push((part, apply(xml, edits)?));
            }
        }
        for (part, xml) in updates {
            self.package.set(part, xml.into_bytes());
        }
        Ok(count)
    }

    /// Insert resolved blocks in slice order. Resolve any deferred inputs *before* calling.
    pub fn insert_before(
        &mut self,
        anchor: &ParagraphHandle,
        blocks: &[BlockData],
        comment_author: Option<&str>,
    ) -> Result<()> {
        self.insert(anchor, blocks, comment_author, false)
    }

    /// Insert resolved blocks in slice order. A rendering failure leaves the DOCX unchanged.
    pub fn insert_after(
        &mut self,
        anchor: &ParagraphHandle,
        blocks: &[BlockData],
        comment_author: Option<&str>,
    ) -> Result<()> {
        self.insert(anchor, blocks, comment_author, true)
    }

    fn insert(
        &mut self,
        anchor: &ParagraphHandle,
        blocks: &[BlockData],
        comment_author: Option<&str>,
        after: bool,
    ) -> Result<()> {
        let position = self.with_paragraph(anchor, |_, node| {
            if anchor.part != self.main || !node.parent().is_some_and(|parent| is_w(parent, "body"))
            {
                return Err(Error::message(
                    "insertion requires a top-level body paragraph",
                ));
            }
            if node.tag_name().namespace() != Some(WORD) {
                return Err(Error::message(
                    "cannot insert transitional blocks in a strict document",
                ));
            }
            if text::field_depth(node, after) > 0 {
                return Err(Error::message(
                    "cannot insert blocks inside a complex field",
                ));
            }
            let range = node.range();
            Ok(if after { range.end } else { range.start })
        })?;
        if blocks.is_empty() {
            return Ok(());
        }
        let mut next = self.package.clone();
        let fragment = crate::render::fragment(&mut next, &self.main, blocks, comment_author)?;
        let original = self.package.text(&self.main)?;
        if next.text(&self.main)? != original {
            return Err(Error::message(
                "block rendering unexpectedly changed the main part",
            ));
        }
        let xml = apply(original, vec![(position..position, fragment)])?;
        next.set(self.main.clone(), xml.into_bytes());
        self.package = next;
        self.generation = Arc::new(());
        Ok(())
    }

    fn handle(&self, part: &str, node: Node<'_, '_>) -> ParagraphHandle {
        let mut path: Vec<_> = node
            .ancestors()
            .take_while(Node::is_element)
            .map(|node| {
                node.prev_siblings()
                    .skip(1)
                    .filter(Node::is_element)
                    .count()
            })
            .collect();
        path.reverse();
        ParagraphHandle {
            part: part.to_owned(),
            path,
            generation: self.generation.clone(),
        }
    }

    fn with_paragraph<T>(
        &self,
        handle: &ParagraphHandle,
        f: impl FnOnce(&str, Node<'_, '_>) -> Result<T>,
    ) -> Result<T> {
        if !Arc::ptr_eq(&self.generation, &handle.generation) {
            return Err(Error::message("stale or foreign paragraph handle"));
        }
        let xml = self.package.text(&handle.part)?;
        let tree = parse(xml)?;
        let mut node = tree.root();
        for &index in &handle.path {
            node = elements(node)
                .nth(index)
                .ok_or_else(|| Error::message("paragraph location not found"))?;
        }
        if !is_w(node, "p") {
            return Err(Error::message("paragraph location not found"));
        }
        f(xml, node)
    }

    fn edit_paragraph(
        &mut self,
        handle: &ParagraphHandle,
        f: impl FnOnce(&str, Node<'_, '_>) -> Result<Vec<Edit>>,
    ) -> Result<()> {
        let changed = self.with_paragraph(handle, |xml, node| {
            let edits = f(xml, node)?;
            if edits.is_empty() {
                Ok(None)
            } else {
                apply(xml, edits).map(Some)
            }
        })?;
        if let Some(xml) = changed {
            self.package.set(handle.part.clone(), xml.into_bytes());
        }
        Ok(())
    }
}

type Edit = (Range<usize>, String);

fn parse(xml: &str) -> Result<Document<'_>> {
    Document::parse(xml).map_err(|error| Error::message(format!("invalid Word XML: {error}")))
}

fn is_w(node: Node<'_, '_>, local: &str) -> bool {
    let tag = node.tag_name();
    matches!(tag.namespace(), Some(WORD | STRICT_WORD)) && tag.name() == local
}

fn elements<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(Node::is_element)
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    elements(node).find(|node| is_w(*node, name))
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((WORD, name))
        .or_else(|| node.attribute((STRICT_WORD, name)))
}

fn body<'a, 'input>(tree: &'a Document<'input>) -> Result<Node<'a, 'input>> {
    let root = tree.root_element();
    if !is_w(root, "document") {
        return Err(Error::message("expected Word document root"));
    }
    child(root, "body").ok_or_else(|| Error::message("missing Word document body"))
}

fn splice(xml: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut changed = String::with_capacity(xml.len());
    let mut cursor = 0;
    for (range, replacement) in edits {
        debug_assert!(cursor <= range.start && range.start <= range.end);
        changed.push_str(&xml[cursor..range.start]);
        changed.push_str(&replacement);
        cursor = range.end;
    }
    changed.push_str(&xml[cursor..]);
    changed
}

fn apply(xml: &str, edits: Vec<Edit>) -> Result<String> {
    let changed = splice(xml, edits);
    parse(&changed)?;
    Ok(changed)
}
