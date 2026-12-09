use super::*;

const CORE_REL: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const CORE_NS: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const CORE_TYPE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
const TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

impl Docx {
    /// Read the package's Dublin Core title, if present.
    pub fn title(&self) -> Result<Option<String>> {
        self.core_property("title")
    }

    /// Read the package's Dublin Core creator, if present.
    pub fn creator(&self) -> Result<Option<String>> {
        self.core_property("creator")
    }

    /// Set the package's Dublin Core title without rebuilding the document.
    pub fn set_title(&mut self, value: &str) -> Result<()> {
        self.set_core_property("title", value)
    }

    /// Set the package's Dublin Core creator without rebuilding the document.
    pub fn set_creator(&mut self, value: &str) -> Result<()> {
        self.set_core_property("creator", value)
    }

    fn core_property(&self, name: &str) -> Result<Option<String>> {
        let Some(part) = core_part(&self.package)? else {
            return Ok(None);
        };
        let tree = core_tree(self.package.text(&part)?)?;
        Ok(property(&tree, name)?.map(|node| {
            node.children()
                .filter(|child| child.is_text())
                .filter_map(|child| child.text())
                .collect()
        }))
    }

    fn set_core_property(&mut self, name: &str, value: &str) -> Result<()> {
        let value = escape_text(value)?;
        let mut package = self.package.clone();
        let part = core_part(&package)?;
        match part {
            Some(part) => {
                let xml = update_property(package.text(&part)?, name, &value)?;
                package.set(part, xml.into_bytes());
            }
            None => {
                let part = fresh_core_part(&package)?;
                let xml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><cp:coreProperties xmlns:cp=\"{CORE_NS}\"><dc:{name} xmlns:dc=\"{DC_NS}\">{value}</dc:{name}></cp:coreProperties>"
                );
                package.ensure_override(&part, CORE_TYPE)?;
                package.add_relationship("", CORE_REL, &part)?;
                package.set(part, xml.into_bytes());
            }
        }
        self.package = package;
        Ok(())
    }
}

fn core_part(package: &Package) -> Result<Option<String>> {
    let mut matches = package
        .relationships("")?
        .into_iter()
        .filter(|r| r.kind == CORE_REL);
    let Some(rel) = matches.next() else {
        return Ok(None);
    };
    if rel.external || matches.next().is_some() {
        return Err(Error::message("invalid core properties relationship"));
    }
    Ok(Some(resolve_target("", &rel.target)?))
}

fn core_tree(xml: &str) -> Result<Document<'_>> {
    let tree = Document::parse(xml)
        .map_err(|e| Error::message(format!("invalid core properties XML: {e}")))?;
    if !tree
        .root_element()
        .has_tag_name((CORE_NS, "coreProperties"))
    {
        return Err(Error::message("invalid core properties root"));
    }
    // Both singleton fields must be unambiguous, even when editing only one.
    property(&tree, "title")?;
    property(&tree, "creator")?;
    Ok(tree)
}

fn property<'a, 'input>(
    tree: &'a Document<'input>,
    name: &str,
) -> Result<Option<Node<'a, 'input>>> {
    let mut nodes = tree
        .root_element()
        .children()
        .filter(|n| n.has_tag_name((DC_NS, name)));
    let node = nodes.next();
    if nodes.next().is_some() || node.is_some_and(|n| n.children().any(|child| child.is_element()))
    {
        return Err(Error::message(format!("invalid core property: {name}")));
    }
    Ok(node)
}

fn escape_text(value: &str) -> Result<String> {
    if value.chars().any(|c| !matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')) {
        return Err(Error::message("invalid XML character"));
    }
    Ok(value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#xD;"))
}

// Locate the end of a start tag without mistaking a quoted '>' for its end.
fn start_tag_end(xml: &str) -> Result<usize> {
    let mut quote = None;
    for (i, c) in xml.char_indices() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None, '>') => return Ok(i + 1),
            _ => {}
        }
    }
    Err(Error::message("invalid XML start tag"))
}

fn update_property(xml: &str, name: &str, value: &str) -> Result<String> {
    let tree = core_tree(xml)?;
    let root = tree.root_element();
    let node = property(&tree, name)?;
    if let Some(node) = node {
        let range = node.range();
        let fragment = &xml[range.clone()];
        let end = start_tag_end(fragment)?;
        if fragment[..end].ends_with("/>") {
            let qname_end = fragment[1..]
                .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
                .ok_or_else(|| Error::message("invalid property tag"))?
                + 1;
            let qname = &fragment[1..qname_end];
            return Ok(format!(
                "{}>{value}</{qname}>{}",
                &xml[..range.start + end - 2],
                &xml[range.end..]
            ));
        }
        let close = fragment
            .rfind("</")
            .ok_or_else(|| Error::message("missing property closing tag"))?;
        return Ok(format!(
            "{}{value}{}",
            &xml[..range.start + end],
            &xml[range.start + close..]
        ));
    }
    let range = root.range();
    let fragment = &xml[range.clone()];
    let record = format!("<dc:{name} xmlns:dc=\"{DC_NS}\">{value}</dc:{name}>");
    let end = start_tag_end(fragment)?;
    if fragment[..end].ends_with("/>") {
        let qname_end = fragment[1..]
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .ok_or_else(|| Error::message("invalid core root tag"))?
            + 1;
        let qname = &fragment[1..qname_end];
        Ok(format!(
            "{}>{record}</{qname}>{}",
            &xml[..range.start + end - 2],
            &xml[range.end..]
        ))
    } else {
        let close = fragment
            .rfind("</")
            .ok_or_else(|| Error::message("missing core root closing tag"))?
            + range.start;
        Ok(format!("{}{record}{}", &xml[..close], &xml[close..]))
    }
}

fn fresh_core_part(package: &Package) -> Result<String> {
    let mut reserved = Vec::new();
    if package.get("[Content_Types].xml").is_some() {
        let tree = Document::parse(package.text("[Content_Types].xml")?)
            .map_err(|e| Error::message(format!("invalid content types XML: {e}")))?;
        if !tree.root_element().has_tag_name((TYPES_NS, "Types")) {
            return Err(Error::message("invalid content types root"));
        }
        for node in tree
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((TYPES_NS, "Override")))
        {
            let part = node
                .attribute("PartName")
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::message("missing content type PartName"))?;
            reserved.push(part.trim_start_matches('/').to_owned());
        }
    }
    for n in 0u64.. {
        let part = if n == 0 {
            "docProps/core.xml".to_owned()
        } else {
            format!("docProps/core{n}.xml")
        };
        if !package.names().any(|name| name.eq_ignore_ascii_case(&part))
            && !reserved.iter().any(|name| name.eq_ignore_ascii_case(&part))
        {
            return Ok(part);
        }
    }
    Err(Error::message("no core properties part name available"))
}
