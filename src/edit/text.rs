use std::{borrow::Cow, collections::BTreeMap};

use super::*;

const XML: &str = "http://www.w3.org/XML/1998/namespace";

struct Piece<'a, 'input> {
    node: Node<'a, 'input>,
    run: Node<'a, 'input>,
    text: Cow<'a, str>,
    range: Range<usize>,
    region: usize,
    editable: bool,
}

struct Layout<'a, 'input> {
    pieces: Vec<Piece<'a, 'input>>,
    text: String,
    has_opaque: bool,
    layout_breaks: Vec<usize>,
}

impl<'a, 'input> Layout<'a, 'input> {
    fn new(para: Node<'a, 'input>) -> Self {
        Self::with_fields(para, field_depth(para, false))
    }

    fn with_fields(para: Node<'a, 'input>, mut fields: usize) -> Self {
        let mut layout = Self {
            pieces: Vec::new(),
            text: String::new(),
            has_opaque: false,
            layout_breaks: Vec::new(),
        };
        let mut offset = 0;
        let mut region = 0;
        layout.has_opaque = fields > 0;
        for block in elements(para) {
            let hyperlink = is_w(block, "hyperlink");
            let runs = if hyperlink {
                elements(block).collect()
            } else {
                vec![block]
            };
            for run in runs {
                if !is_w(run, "r") {
                    if !["pPr", "proofErr"].iter().any(|name| is_w(run, name)) {
                        region += 1;
                        // Anchors are preserved by clearing text; opaque inlines must not
                        // silently survive an operation advertised as setting paragraph text.
                        layout.has_opaque |= ![
                            "bookmarkStart",
                            "bookmarkEnd",
                            "commentRangeStart",
                            "commentRangeEnd",
                        ]
                        .iter()
                        .any(|name| is_w(run, name));
                    }
                    continue;
                }
                let tracked =
                    child(run, "rPr").is_some_and(|props| child(props, "rPrChange").is_some());
                for inline in elements(run) {
                    if let Some(text) = inspect::inline_text(inline) {
                        let editable = !hyperlink
                            && fields == 0
                            && !tracked
                            && (plain_text_node(inline) || plain_control(inline));
                        layout.has_opaque |= !editable;
                        let end = offset + text.chars().count();
                        layout.text.push_str(&text);
                        layout.pieces.push(Piece {
                            node: inline,
                            run,
                            text,
                            range: offset..end,
                            region,
                            editable,
                        });
                        offset = end;
                    } else if !["rPr", "lastRenderedPageBreak"]
                        .iter()
                        .any(|name| is_w(inline, name))
                    {
                        region += 1;
                        layout.has_opaque |= !is_w(inline, "commentReference");
                        if layout_break(inline) {
                            layout.layout_breaks.push(offset);
                        }
                        if is_w(inline, "fldChar") {
                            match attr(inline, "fldCharType") {
                                Some("begin") => fields += 1,
                                Some("end") if fields > 0 => fields -= 1,
                                _ => (),
                            }
                        }
                    }
                }
            }
        }
        layout
    }

    fn selected(&self, range: &Range<usize>) -> Result<Vec<&Piece<'a, 'input>>> {
        if range.start > range.end || range.end > self.text.chars().count() {
            return Err(Error::message("paragraph character range out of bounds"));
        }
        if range.is_empty() {
            return Ok(Vec::new());
        }
        let pieces: Vec<_> = self
            .pieces
            .iter()
            .filter(|p| {
                p.range.start < range.end && p.range.end > range.start && !p.range.is_empty()
            })
            .collect();
        if let Some(first) = pieces.first()
            && pieces
                .iter()
                .any(|p| !p.editable || p.region != first.region)
        {
            return Err(Error::message(
                "text edit touches or crosses unsupported inline markup",
            ));
        }
        Ok(pieces)
    }
}

// Complex Word fields may span paragraphs. Text boxes have independent stories.
pub(super) fn field_depth(para: Node<'_, '_>, after: bool) -> usize {
    let bounds = para.range();
    let edge = if after { bounds.end } else { bounds.start };
    fields(para.document().root_element())
        .take_while(|node| node.range().start < edge)
        .fold(0, advance_field_depth)
}

fn fields<'a, 'input>(root: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    root.descendants()
        .filter(|node| is_w(*node, "fldChar") && !node.ancestors().any(|n| is_w(n, "txbxContent")))
}

fn advance_field_depth(depth: usize, node: Node<'_, '_>) -> usize {
    match attr(node, "fldCharType") {
        Some("begin") => depth + 1,
        Some("end") => depth.saturating_sub(1),
        _ => depth,
    }
}

fn plain_text_node(node: Node<'_, '_>) -> bool {
    is_w(node, "t")
        && node.children().all(|n| n.is_text())
        && node
            .attributes()
            .all(|a| a.namespace() == Some(XML) && a.name() == "space")
}

fn plain_control(node: Node<'_, '_>) -> bool {
    !node.has_children()
        && if is_w(node, "br") {
            matches!(attr(node, "type"), None | Some("textWrapping"))
                && node.attributes().all(|a| {
                    matches!(a.namespace(), Some(WORD | STRICT_WORD)) && a.name() == "type"
                })
        } else {
            ["tab", "cr", "noBreakHyphen"]
                .iter()
                .any(|name| is_w(node, name))
                && node.attributes().len() == 0
        }
}

fn layout_break(node: Node<'_, '_>) -> bool {
    is_w(node, "br") && matches!(attr(node, "type"), Some("page" | "column"))
}

fn byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(offset, _)| offset)
}

fn local_range(piece: &Piece<'_, '_>, range: &Range<usize>) -> Range<usize> {
    byte(&piece.text, range.start.saturating_sub(piece.range.start))
        ..byte(
            &piece.text,
            range.end.min(piece.range.end) - piece.range.start,
        )
}

pub(super) fn check_needle(needle: &str) -> Result<()> {
    if needle.is_empty() {
        return Err(Error::message("literal search must not be empty"));
    }
    Ok(())
}

pub(super) fn matches(text: &str, needle: &str) -> Vec<Range<usize>> {
    let mut byte_end = 0;
    let mut char_end = 0;
    let width = needle.chars().count();
    text.match_indices(needle)
        .map(|(offset, _)| {
            let start = char_end + text[byte_end..offset].chars().count();
            char_end = start + width;
            byte_end = offset + needle.len();
            start..char_end
        })
        .collect()
}

pub(super) fn replace_in_blocks(
    xml: &str,
    root: Node<'_, '_>,
    needle: &str,
    value: &str,
    count: &mut usize,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    let mut fields = fields(root).peekable();
    let mut depth = 0;
    for node in root.descendants().filter(|node| {
        if !is_w(*node, "p") {
            return false;
        }
        let mut parent = node.parent();
        while let Some(cell) = parent.filter(|n| is_w(*n, "tc")) {
            parent = cell
                .parent()
                .filter(|n| is_w(*n, "tr"))
                .and_then(|n| n.parent())
                .filter(|n| is_w(*n, "tbl"))
                .and_then(|n| n.parent());
        }
        parent == Some(root)
    }) {
        while fields
            .peek()
            .is_some_and(|field| field.range().start < node.range().start)
        {
            depth = advance_field_depth(depth, fields.next().expect("field was peeked"));
        }
        let layout = Layout::with_fields(node, depth);
        let matches = matches(&layout.text, needle);
        let updates = plain_replacements(xml, &layout, matches.iter().cloned(), value)?;
        *count += matches.len();
        edits.extend(updates);
    }
    Ok(())
}

fn plain_replacements(
    xml: &str,
    layout: &Layout<'_, '_>,
    ranges: impl IntoIterator<Item = Range<usize>>,
    value: &str,
) -> Result<Vec<Edit>> {
    let mut updates: BTreeMap<usize, (&Piece<'_, '_>, Vec<Edit>)> = BTreeMap::new();
    for range in ranges {
        for (i, piece) in layout.selected(&range)?.into_iter().enumerate() {
            updates
                .entry(piece.node.range().start)
                .or_insert_with(|| (piece, Vec::new()))
                .1
                .push((
                    local_range(piece, &range),
                    if i == 0 {
                        value.to_owned()
                    } else {
                        String::new()
                    },
                ));
        }
    }
    updates
        .into_values()
        .filter_map(|(piece, changes)| {
            let value = splice(&piece.text, changes);
            if value == piece.text {
                return None;
            }
            Some(rewrite_inline(xml, piece, &value).map(|value| (piece.node.range(), value)))
        })
        .collect()
}

pub(super) fn replace(
    xml: &str,
    para: Node<'_, '_>,
    range: Range<usize>,
    value: &str,
    format: Option<&RunFormat>,
) -> Result<Vec<Edit>> {
    let layout = Layout::new(para);
    let pieces = layout.selected(&range)?;
    let format = format.filter(|format| **format != RunFormat::default());
    if range.is_empty() {
        return insert_text(xml, para, &layout, range.start, value, format);
    }
    if let Some(format) = format.filter(|_| !value.is_empty()) {
        let first = pieces[0];
        let changes = pieces
            .iter()
            .copied()
            .take_while(|piece| piece.run == first.run)
            .enumerate()
            .map(|(i, piece)| {
                (
                    piece,
                    local_range(piece, &range),
                    Some(if i == 0 { value } else { "" }),
                )
            });
        let mut edits = vec![split_run(xml, first.run, changes, format)?];
        for piece in pieces
            .into_iter()
            .skip_while(|piece| piece.run == first.run)
        {
            let remaining = splice(
                &piece.text,
                vec![(local_range(piece, &range), String::new())],
            );
            edits.push((piece.node.range(), rewrite_inline(xml, piece, &remaining)?));
        }
        return Ok(edits);
    }
    plain_replacements(xml, &layout, [range], value)
}

pub(super) fn style(
    xml: &str,
    para: Node<'_, '_>,
    range: Range<usize>,
    format: &RunFormat,
) -> Result<Vec<Edit>> {
    let layout = Layout::new(para);
    style_ranges(xml, &layout, [range], format)
}

pub(super) fn style_literal(
    xml: &str,
    para: Node<'_, '_>,
    needle: &str,
    format: &RunFormat,
) -> Result<(usize, Vec<Edit>)> {
    let layout = Layout::new(para);
    let ranges = matches(&layout.text, needle);
    let count = ranges.len();
    Ok((count, style_ranges(xml, &layout, ranges, format)?))
}

fn style_ranges(
    xml: &str,
    layout: &Layout<'_, '_>,
    ranges: impl IntoIterator<Item = Range<usize>>,
    format: &RunFormat,
) -> Result<Vec<Edit>> {
    let mut changes = BTreeMap::<usize, (_, Vec<_>)>::new();
    for range in ranges {
        for piece in layout.selected(&range)? {
            changes
                .entry(piece.run.range().start)
                .or_insert_with(|| (piece.run, Vec::new()))
                .1
                .push((piece, local_range(piece, &range), None));
        }
    }
    let mut edits = Vec::new();
    if *format != RunFormat::default() {
        for (run, changes) in changes.into_values() {
            edits.push(split_run(xml, run, changes, format)?);
        }
    }
    Ok(edits)
}

pub(super) fn set(xml: &str, para: Node<'_, '_>, value: &str) -> Result<Vec<Edit>> {
    let layout = Layout::new(para);
    if layout.has_opaque {
        return Err(Error::message(
            "cannot set text in paragraph with unsupported inline markup",
        ));
    }
    if layout.text.is_empty() {
        return insert_text(xml, para, &layout, 0, value, None);
    }
    layout.selected(&(0..layout.text.chars().count()))?;
    // A set preserves run/paragraph properties and pins existing markers in place.
    let mut edits = Vec::new();
    for (i, piece) in layout
        .pieces
        .iter()
        .filter(|p| !p.text.is_empty())
        .enumerate()
    {
        let value = if i == 0 { value } else { "" };
        if piece.text != value {
            edits.push((piece.node.range(), rewrite_inline(xml, piece, value)?));
        }
    }
    Ok(edits)
}

fn insert_text(
    xml: &str,
    para: Node<'_, '_>,
    layout: &Layout<'_, '_>,
    offset: usize,
    value: &str,
    format: Option<&RunFormat>,
) -> Result<Vec<Edit>> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if layout.layout_breaks.contains(&offset) {
        return Err(Error::message(
            "cannot insert text at a page or column break",
        ));
    }
    // Prefer the run on the right of a boundary, or the last run at paragraph end.
    let piece = layout
        .pieces
        .iter()
        .find(|p| p.range.contains(&offset))
        .or_else(|| layout.pieces.last());
    if let Some(piece) = piece {
        if !piece.editable {
            return Err(Error::message(
                "cannot insert into unsupported inline markup",
            ));
        }
        let at = byte(&piece.text, offset - piece.range.start);
        if let Some(format) = format {
            return Ok(vec![split_run(
                xml,
                piece.run,
                [(piece, at..at, Some(value))],
                format,
            )?]);
        }
        if plain_control(piece.node) {
            let bounds = piece.node.range();
            let edge = if at == 0 { bounds.start } else { bounds.end };
            return Ok(vec![(edge..edge, new_text(piece.run, value)?)]);
        }
        let updated = splice(&piece.text, vec![(at..at, value.to_owned())]);
        return Ok(vec![(
            piece.node.range(),
            rewrite_inline(xml, piece, &updated)?,
        )]);
    }
    if layout.has_opaque {
        return Err(Error::message(
            "cannot insert into unsupported inline markup",
        ));
    }
    let run = node_xml(
        para,
        None,
        "r",
        "",
        &format!(
            "{}{}",
            patch_properties(xml, para, None, format)?,
            new_text(para, value)?
        ),
    );
    Ok(vec![append_child(xml, para, &run)?])
}

// `None` styles the original text; `Some` replaces it (possibly with nothing).
fn split_run<'a, 'input, 'p, 'value>(
    xml: &str,
    run: Node<'a, 'input>,
    changes: impl IntoIterator<Item = (&'p Piece<'a, 'input>, Range<usize>, Option<&'value str>)>,
    format: &RunFormat,
) -> Result<Edit>
where
    'a: 'p,
    'input: 'p,
{
    let run_range = run.range();
    let props = child(run, "rPr");
    let mut inlines = elements(run).peekable();
    if props.is_some() && inlines.next() != props {
        return Err(Error::message("unexpected run property position"));
    }
    if inlines.peek().is_none() {
        return Err(Error::message("run has no inline content"));
    }
    if run.children().any(|node| {
        node.is_comment()
            || node.is_pi()
            || node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty())
    }) {
        return Err(Error::message("cannot split run with unsupported markup"));
    }
    let first_child = run
        .first_child()
        .expect("run has inline content")
        .range()
        .start;
    let before_props = props.map_or("", |node| &xml[first_child..node.range().start]);
    let closing = xml[..run_range.end]
        .rfind("</")
        .expect("run has a closing tag");
    let original_props = props.map_or("", |node| &xml[node.range()]);
    let patched = patch_properties(xml, run, props, Some(format))?;
    // Copy the run wrapper and properties, not its inline children. Untouched
    // XML (including zero-width markers) goes into exactly one fragment.
    let mut rendered = String::new();
    let mut styled = None;
    let mut append = |raw: &str, style: Option<bool>| {
        if raw.is_empty() {
            return;
        }
        let style = style.or(styled).unwrap_or(false);
        if styled != Some(style) {
            if styled.is_some() {
                rendered.push_str(&xml[closing..run_range.end]);
            }
            rendered.push_str(&xml[run_range.start..first_child]);
            if styled.is_none() {
                rendered.push_str(before_props);
            }
            rendered.push_str(if style { &patched } else { original_props });
            styled = Some(style);
        }
        rendered.push_str(raw);
    };
    let mut changes = changes.into_iter().peekable();
    let mut cursor = props.map_or(first_child, |node| node.range().end);
    for inline in inlines {
        let bounds = inline.range();
        let gap = &xml[cursor..bounds.start];
        if !gap.trim().is_empty() || is_w(inline, "rPr") {
            return Err(Error::message("cannot split run with unsupported markup"));
        }
        // Formatting whitespace has no style; leave it next to its original neighbor.
        append(gap, None);
        cursor = bounds.end;
        if changes
            .peek()
            .is_none_or(|(piece, _, _)| piece.node != inline)
        {
            let style = if is_w(inline, "lastRenderedPageBreak") {
                None
            } else {
                Some(false)
            };
            append(&xml[bounds], style);
            continue;
        }
        let piece = changes.peek().expect("change was peeked").0;
        let mut offset = 0;
        while changes
            .peek()
            .is_some_and(|(piece, _, _)| piece.node == inline)
        {
            let (_, range, value) = changes.next().expect("change was peeked");
            if range.start > offset {
                append(
                    &rewrite_inline(xml, piece, &piece.text[offset..range.start])?,
                    Some(false),
                );
            }
            if let Some(value) = value {
                if !value.is_empty() {
                    append(&new_text(run, value)?, Some(true));
                }
            } else {
                append(
                    &rewrite_inline(xml, piece, &piece.text[range.clone()])?,
                    Some(true),
                );
            }
            offset = range.end;
        }
        if offset < piece.text.len() {
            append(
                &rewrite_inline(xml, piece, &piece.text[offset..])?,
                Some(false),
            );
        }
    }
    let tail = &xml[cursor..closing];
    if !tail.trim().is_empty() || changes.next().is_some() {
        return Err(Error::message("cannot split run with unsupported markup"));
    }
    append(tail, None);
    rendered.push_str(&xml[closing..run_range.end]);
    Ok((run_range, rendered))
}

fn relative(range: &Range<usize>, start: usize) -> Range<usize> {
    (range.start - start)..(range.end - start)
}

fn patch_properties(
    xml: &str,
    parent: Node<'_, '_>,
    props: Option<Node<'_, '_>>,
    format: Option<&RunFormat>,
) -> Result<String> {
    let Some(format) = format else {
        return Ok(String::new());
    };
    let namespace_context = props.unwrap_or(parent);
    let mut changes = Vec::new();
    if let Some(font) = &format.font {
        let font = escape(font)?;
        changes.push((
            "rFonts",
            format!(" w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:eastAsia=\"{font}\" w:cs=\"{font}\""),
        ));
    }
    for (name, value) in [("b", format.bold), ("i", format.italic)] {
        if let Some(value) = value {
            changes.push((name, format!(" w:val=\"{}\"", u8::from(value))));
        }
    }
    if let Some([r, g, b]) = format.color {
        changes.push(("color", format!(" w:val=\"{r:02X}{g:02X}{b:02X}\"")));
    }
    if let Some(size) = format.size_half_points {
        if size == 0 {
            return Err(Error::message("run size must be positive"));
        }
        changes.push(("sz", format!(" w:val=\"{size}\"")));
        changes.push(("szCs", format!(" w:val=\"{size}\"")));
    }
    if let Some(value) = format.underline {
        changes.push((
            "u",
            format!(" w:val=\"{}\"", if value { "single" } else { "none" }),
        ));
    }
    if let Some(value) = format.superscript {
        changes.push((
            "vertAlign",
            format!(
                " w:val=\"{}\"",
                if value { "superscript" } else { "baseline" }
            ),
        ));
    }

    let mut added = String::new();
    let mut edits = Vec::new();
    for (name, attrs) in changes {
        let property = node_xml(namespace_context, None, name, &attrs, "");
        let mut originals = props
            .into_iter()
            .flat_map(elements)
            .filter(|p| is_w(*p, name));
        if let Some(original) = originals.next() {
            if originals.next().is_some() {
                return Err(Error::message("duplicate run property"));
            }
            if original.has_children()
                || original.attributes().any(|attribute| {
                    !matches!(attribute.namespace(), Some(WORD | STRICT_WORD))
                        || !known_property_attribute(name, attribute.name())
                })
            {
                return Err(Error::message(
                    "cannot replace run property with unsupported markup",
                ));
            }
            edits.push((original.range(), property));
        } else {
            added.push_str(&property);
        }
    }
    let Some(props) = props else {
        return Ok(node_xml(parent, None, "rPr", "", &added));
    };
    if !added.is_empty() {
        edits.push(append_child(xml, props, &added)?);
    }
    let bounds = props.range();
    Ok(splice(
        &xml[bounds.clone()],
        edits
            .into_iter()
            .map(|(r, s)| (relative(&r, bounds.start), s))
            .collect(),
    ))
}

fn known_property_attribute(property: &str, name: &str) -> bool {
    match property {
        "rFonts" => matches!(
            name,
            "ascii"
                | "hAnsi"
                | "eastAsia"
                | "cs"
                | "asciiTheme"
                | "hAnsiTheme"
                | "eastAsiaTheme"
                | "cstheme"
                | "hint"
        ),
        "color" => matches!(name, "val" | "themeColor" | "themeTint" | "themeShade"),
        "u" => matches!(
            name,
            "val" | "color" | "themeColor" | "themeTint" | "themeShade"
        ),
        _ => name == "val",
    }
}

fn append_child(xml: &str, node: Node<'_, '_>, value: &str) -> Result<Edit> {
    let raw = &xml[node.range()];
    if raw.ends_with("/>") {
        let start = node.range().end - 2;
        let qname = raw[1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        return Ok((start..node.range().end, format!(">{value}</{qname}>")));
    }
    let end = node.range().start
        + raw
            .rfind("</")
            .ok_or_else(|| Error::message("missing element closing tag"))?;
    Ok((end..end, value.to_owned()))
}

fn rewrite_inline(xml: &str, piece: &Piece<'_, '_>, value: &str) -> Result<String> {
    if value == piece.text {
        return Ok(xml[piece.node.range()].to_owned());
    }
    let prefix_scope = piece.run;
    // Plain supported text nodes carry only xml:space, so regeneration cannot erase
    // unknown attributes. Every sibling outside the touched range stays byte-identical.
    new_text(prefix_scope, value)
}

fn new_text(scope: Node<'_, '_>, value: &str) -> Result<String> {
    let mut xml = String::new();
    let mut start = 0;
    let mut chars = value.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        let name = match ch {
            '\t' => "tab",
            '\r' | '\n' => "br",
            _ => continue,
        };
        if index > start {
            xml.push_str(&node_xml(
                scope,
                None,
                "t",
                " xml:space=\"preserve\"",
                &escape(&value[start..index])?,
            ));
        }
        xml.push_str(&node_xml(scope, None, name, "", ""));
        start = index + 1;
        if ch == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
            chars.next();
            start += 1;
        }
    }
    if start < value.len() || value.is_empty() {
        xml.push_str(&node_xml(
            scope,
            None,
            "t",
            " xml:space=\"preserve\"",
            &escape(&value[start..])?,
        ));
    }
    Ok(xml)
}

fn node_xml(
    scope: Node<'_, '_>,
    ns: Option<&str>,
    name: &str,
    attrs: &str,
    content: &str,
) -> String {
    let ns = ns.unwrap_or_else(|| scope.tag_name().namespace().unwrap_or(WORD));
    let binding = if scope.lookup_namespace_uri(Some("w")) == Some(ns) {
        String::new()
    } else {
        format!(" xmlns:w=\"{ns}\"")
    };
    if content.is_empty() {
        format!("<w:{name}{binding}{attrs}/>")
    } else {
        format!("<w:{name}{binding}{attrs}>{content}</w:{name}>")
    }
}

fn escape(value: &str) -> Result<String> {
    if value.chars().any(|c| !matches!(c, '\t' | '\r' | '\n' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')) {
        return Err(Error::message("invalid XML character"));
    }
    Ok(value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;"))
}
