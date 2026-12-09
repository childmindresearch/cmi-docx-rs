use super::*;
use crate::package::resolve_target;

const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

pub(super) struct Assets<'a> {
    pub(super) package: &'a mut Package,
    main: &'a str,
    author: &'a str,
    drawings: HashSet<u32>,
    comment_ids: HashSet<u32>,
    next_drawing: u32,
    next_comment: u32,
    occupied_parts: HashSet<String>,
    comments_part: Option<String>,
    comments: String,
}

impl<'a> Assets<'a> {
    pub(super) fn new(
        package: &'a mut Package,
        main: &'a str,
        author: Option<&'a str>,
    ) -> Result<Self> {
        let comments_part = linked_part(package, main, "comments")?;
        let mut occupied_parts: HashSet<_> = package.names().map(str::to_ascii_lowercase).collect();
        if package.get("[Content_Types].xml").is_some() {
            let manifest = parse(package.text("[Content_Types].xml")?, "[Content_Types].xml")?;
            occupied_parts.extend(manifest.root_element().children().filter_map(|node| {
                node.has_tag_name((
                    "http://schemas.openxmlformats.org/package/2006/content-types",
                    "Override",
                ))
                .then(|| {
                    node.attribute("PartName")
                        .and_then(|name| name.strip_prefix('/'))
                })
                .flatten()
                .map(str::to_ascii_lowercase)
            }));
        }
        let mut assets = Self {
            package,
            main,
            author: author.unwrap_or("Author"),
            drawings: HashSet::new(),
            comment_ids: HashSet::new(),
            next_drawing: 1,
            next_comment: 0,
            occupied_parts,
            comments_part,
            comments: String::new(),
        };
        let mut stories = vec![main.to_owned()];
        for rel in assets.package.relationships(main)? {
            if rel.external {
                continue;
            }
            if let Ok(target) = resolve_target(main, &rel.target) {
                assets.occupied_parts.insert(target.to_ascii_lowercase());
            }
            if [
                "header",
                "footer",
                "footnotes",
                "endnotes",
                "glossaryDocument",
            ]
            .iter()
            .any(|kind| rel.kind == relationship(kind))
            {
                stories.push(resolve_target(main, &rel.target)?);
            }
        }
        stories.extend(assets.comments_part.iter().cloned());
        for part in stories {
            // The new main part has not yet been emitted.
            if part == main && assets.package.get(&part).is_none() {
                continue;
            }
            let xml = parse(assets.package.text(&part)?, &part)?;
            for node in xml.descendants().filter(roxmltree::Node::is_element) {
                if node.has_tag_name((WP, "docPr")) || node.has_tag_name((PIC, "cNvPr")) {
                    if let Some(id) = numeric_id(node.attribute("id")) {
                        assets.drawings.insert(id);
                    }
                } else if node.tag_name().namespace() == Some(W)
                    && matches!(
                        node.tag_name().name(),
                        "comment" | "commentRangeStart" | "commentRangeEnd" | "commentReference"
                    )
                    && let Some(id) = numeric_id(node.attribute((W, "id")))
                {
                    assets.comment_ids.insert(id);
                }
            }
        }
        Ok(assets)
    }

    pub(super) fn fresh_part(
        &mut self,
        source: &str,
        folder: &str,
        prefix: &str,
        extension: &str,
    ) -> String {
        let parent = parent(source);
        let base = if folder.is_empty() {
            parent.to_owned()
        } else {
            format!("{parent}{folder}/")
        };
        (1..)
            .map(|n| format!("{base}{prefix}{n}.{extension}"))
            .find(|name| self.occupied_parts.insert(name.to_ascii_lowercase()))
            .expect("available part name")
    }

    pub(super) fn link(&mut self, source: &str, kind: &str, part: &str) -> Result<String> {
        let target = part
            .strip_prefix(parent(source))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("/{part}"));
        self.package
            .add_relationship(source, &relationship(kind), &target)
    }

    pub(super) fn reserve_part(&mut self, part: &str) -> bool {
        self.occupied_parts.insert(part.to_ascii_lowercase())
    }

    pub(super) fn start_comment(
        &mut self,
        out: &mut String,
        comment: Option<&str>,
    ) -> Result<Option<u32>> {
        let Some(comment) = comment else {
            return Ok(None);
        };
        // Keep the same native markup in every story. Word may discard review
        // anchors outside the main story; emitting them is not a display guarantee.
        let id = allocate_id(&mut self.comment_ids, &mut self.next_comment)?;
        write!(out, "<w:commentRangeStart w:id=\"{id}\"/>").unwrap();
        write!(
            self.comments,
            "<w:comment xmlns:w=\"{W}\" w:id=\"{id}\" w:author=\"{}\">",
            escape(self.author)
        )
        .unwrap();
        for (index, line) in comment
            .replace("\r\n", "\n")
            .split(['\r', '\n'])
            .enumerate()
        {
            self.comments.push_str("<w:p><w:r>");
            if index == 0 {
                self.comments.push_str("<w:annotationRef/></w:r><w:r>");
            }
            text_nodes(&mut self.comments, line);
            self.comments.push_str("</w:r></w:p>");
        }
        self.comments.push_str("</w:comment>");
        Ok(Some(id))
    }

    pub(super) fn end_comment(out: &mut String, id: Option<u32>) {
        if let Some(id) = id {
            write!(
                out,
                "<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>"
            )
            .unwrap();
        }
    }

    pub(super) fn finish(mut self) -> Result<()> {
        if self.comments.is_empty() {
            return Ok(());
        }
        if let Some(part) = self.comments_part {
            let xml = append_comments(self.package.text(&part)?, &part, &self.comments)?;
            set_xml(self.package, &part, xml)
        } else {
            let main = self.main;
            let conventional = format!("{}comments.xml", parent(main));
            let part = if self.reserve_part(&conventional) {
                conventional
            } else {
                self.fresh_part(main, "", "comments", "xml")
            };
            set_xml(self.package, &part, word_part("comments", &self.comments))?;
            self.package
                .ensure_override(&part, &format!("{MIME}.comments+xml"))?;
            self.link(main, "comments", &part)?;
            Ok(())
        }
    }

    pub(super) fn image(&mut self, out: &mut String, source: &str, image: &Image) -> Result<()> {
        let (width, height) = image_dimensions(image)?;
        let id = allocate_id(&mut self.drawings, &mut self.next_drawing)?;
        let part = self.fresh_part(source, "media", "image", "png");
        self.package.set(&part, image.png.clone());
        self.package.ensure_override(&part, "image/png")?;
        let rid = escape(&self.link(source, "image", &part)?);
        let mut alt = String::new();
        for (attribute, value) in [("title", &image.title), ("descr", &image.description)] {
            if let Some(value) = value {
                write!(alt, " {attribute}=\"{}\"", escape(value)).unwrap();
            }
        }
        write!(
            out,
            "<w:r><w:drawing><wp:inline xmlns:wp=\"{WP}\" xmlns:a=\"{A}\" xmlns:pic=\"{PIC}\">"
        )
        .unwrap();
        write!(out, "<wp:extent cx=\"{width}\" cy=\"{height}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\"{alt}/>").unwrap();
        write!(out, "<a:graphic><a:graphicData uri=\"{PIC}\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Picture {id}\"{alt}/><pic:cNvPicPr/></pic:nvPicPr>").unwrap();
        write!(out, "<pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>").unwrap();
        write!(out, "<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{width}\" cy=\"{height}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>").unwrap();
        out.push_str("</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>");
        Ok(())
    }
}

pub(super) fn linked_part(package: &Package, source: &str, kind: &str) -> Result<Option<String>> {
    let kind = relationship(kind);
    let mut links = package
        .relationships(source)?
        .into_iter()
        .filter(|rel| rel.kind == kind);
    let Some(link) = links.next() else {
        return Ok(None);
    };
    if links.next().is_some() || link.external {
        return Err(Error::message(format!(
            "invalid {kind} relationship in {source}"
        )));
    }
    Ok(Some(resolve_target(source, &link.target)?))
}

pub(super) fn parent(part: &str) -> &str {
    part.rfind('/').map_or("", |index| &part[..=index])
}

fn numeric_id(value: Option<&str>) -> Option<u32> {
    value?.trim().parse().ok()
}

fn append_comments(old: &str, part: &str, comments: &str) -> Result<String> {
    let document = parse(old, part)?;
    let root = document.root_element();
    if !root.has_tag_name((W, "comments")) {
        return Err(Error::message(format!("expected comments root in {part}")));
    }
    append_to_root(old, root, comments)
}

fn image_dimensions(image: &Image) -> Result<(u64, u64)> {
    let bad_png = || Error::message("invalid PNG header or pixel dimensions");
    if !image.png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") || image.png.len() < 33 {
        return Err(bad_png());
    }
    let width = u32::from_be_bytes(image.png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(image.png[20..24].try_into().unwrap());
    if !(1..=i32::MAX as u32).contains(&width) || !(1..=i32::MAX as u32).contains(&height) {
        return Err(bad_png());
    }
    // Default to 96 dpi if no size is supplied; 914400 EMU per inch.
    let scale = |extent: u64, numerator: u32, denominator: u32| {
        (u128::from(extent) * u128::from(numerator) + u128::from(denominator / 2))
            / u128::from(denominator)
    };
    let (cx, cy) = match (image.width_emu, image.height_emu) {
        (Some(cx), Some(cy)) => (cx.into(), cy.into()),
        (Some(cx), None) => (cx.into(), scale(cx, height, width)),
        (None, Some(cy)) => (scale(cy, width, height), cy.into()),
        (None, None) => (u128::from(width) * 9525, u128::from(height) * 9525),
    };
    const MAX_POSITIVE_COORDINATE: u128 = 27_273_042_316_900;
    if !(1..=MAX_POSITIVE_COORDINATE).contains(&cx) || !(1..=MAX_POSITIVE_COORDINATE).contains(&cy)
    {
        return Err(Error::message(
            "inline PNG dimensions are outside the OOXML coordinate range",
        ));
    }
    Ok((cx as u64, cy as u64))
}
