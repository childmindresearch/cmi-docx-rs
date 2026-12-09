use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read, Write};

use crate::{Error, Result};

const RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const OFFICE_DOCUMENT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const STRICT_OFFICE_DOCUMENT: &str =
    "http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument";
const MANIFEST: &str = "[Content_Types].xml";
const NEW_MANIFEST: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
    "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
    "<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    "</Types>"
);
const NEW_RELS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>"
);

#[derive(Clone, Default)]
pub(crate) struct Package {
    parts: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Relationship {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) target: String,
    pub(crate) external: bool,
}

fn error(message: impl Into<String>) -> Error {
    Error::message(message)
}

fn valid_name(name: &str, directory: bool) -> bool {
    let name = if directory {
        match name.strip_suffix('/') {
            Some(name) => name,
            None => return false,
        }
    } else {
        name
    };
    !name.is_empty()
        && !name.contains(['\\', ':', '?', '#'])
        && !name.chars().any(char::is_control)
        && name.split('/').all(|segment| {
            !segment.is_empty() && segment != "." && segment != ".." && !unsafe_escape(segment)
        })
}

// Encoded separators or dot segments must not bypass path validation.
fn unsafe_escape(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    lower.contains("%2f") || lower.contains("%5c") || lower.contains("%2e") || lower.contains("%00")
}

fn rels_name(source: &str) -> Result<String> {
    if source.is_empty() {
        return Ok("_rels/.rels".into());
    }
    if !valid_name(source, false) {
        return Err(error(format!("invalid source part: {source}")));
    }
    let (directory, file) = source.rsplit_once('/').unwrap_or(("", source));
    Ok(if directory.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{directory}/_rels/{file}.rels")
    })
}

pub(crate) fn resolve_target(source: &str, target: &str) -> Result<String> {
    if !source.is_empty() && !valid_name(source, false) {
        return Err(error(format!("invalid source part: {source}")));
    }
    if target.is_empty()
        || target.contains(['\\', ':', '?', '#'])
        || target.chars().any(char::is_control)
    {
        return Err(error(format!("invalid relationship target: {target}")));
    }
    let absolute = target.starts_with('/');
    let target = target.strip_prefix('/').unwrap_or(target);
    let mut components: Vec<&str> = if absolute || source.is_empty() {
        Vec::new()
    } else {
        source
            .rsplit_once('/')
            .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect())
    };
    for segment in target.split('/') {
        match segment {
            "" => return Err(error("empty relationship target segment")),
            "." => {}
            ".." => {
                if components.pop().is_none() {
                    return Err(error("relationship target escapes package"));
                }
            }
            _ if unsafe_escape(segment) => return Err(error("unsafe relationship target escape")),
            _ => components.push(segment),
        }
    }
    let name = components.join("/");
    if !valid_name(&name, false) {
        return Err(error("invalid resolved relationship target"));
    }
    Ok(name)
}

fn parse_root<'a>(xml: &'a str, namespace: &str, name: &str) -> Result<roxmltree::Document<'a>> {
    let document =
        roxmltree::Document::parse(xml).map_err(|e| error(format!("invalid XML: {e}")))?;
    if !document.root_element().has_tag_name((namespace, name)) {
        return Err(error(format!("expected {name} root in {namespace}")));
    }
    Ok(document)
}

fn attribute<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Result<&'a str> {
    node.attributes()
        .find(|attribute| attribute.namespace().is_none() && attribute.name() == name)
        .map(|attribute| attribute.value())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error(format!("missing {name} attribute")))
}

fn escaped(value: &str) -> Result<String> {
    if value.chars().any(|c| !matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')) {
        return Err(error("invalid XML character"));
    }
    Ok(value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\t', "&#x9;")
        .replace('\n', "&#xA;")
        .replace('\r', "&#xD;"))
}

// Insert using the root's own QName, preserving all existing XML except the
// slash of a self-closing root, which must become an opening/closing pair.
fn insert_record(xml: &str, namespace: &str, root_name: &str, record: &str) -> Result<String> {
    let document = parse_root(xml, namespace, root_name)?;
    let root = document.root_element();
    let range = root.range();
    let root_xml = &xml[range.clone()];
    let name_end = root_xml[1..]
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .ok_or_else(|| error("invalid root tag"))?
        + 1;
    let qname = &root_xml[1..name_end];
    let prefix = qname.rsplit_once(':').map_or("", |(prefix, _)| prefix);
    let tag = if prefix.is_empty() {
        record.to_owned()
    } else {
        record.replacen('<', &format!("<{prefix}:"), 1)
    };
    let mut result = String::with_capacity(xml.len() + tag.len() + qname.len() + 3);
    if root_xml.ends_with("/>") {
        let slash = range.end - 2;
        result.push_str(&xml[..slash]);
        result.push('>');
        result.push_str(&tag);
        result.push_str("</");
        result.push_str(qname);
        result.push('>');
        result.push_str(&xml[range.end..]);
    } else {
        let closing = root_xml
            .rfind("</")
            .ok_or_else(|| error("missing closing root tag"))?
            + range.start;
        result.push_str(&xml[..closing]);
        result.push_str(&tag);
        result.push_str(&xml[closing..]);
    }
    Ok(result)
}

impl Package {
    fn reject_case_collision(&self, name: &str) -> Result<()> {
        if self
            .parts
            .keys()
            .any(|existing| existing != name && existing.eq_ignore_ascii_case(name))
        {
            return Err(error(format!("conflicting package part name: {name}")));
        }
        Ok(())
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| error(format!("invalid ZIP archive: {e}")))?;
        if archive.has_duplicate_names() {
            return Err(error("duplicate ZIP member names"));
        }
        let mut parts = BTreeMap::new();
        for index in 0..archive.len() {
            let mut file = archive
                .by_index(index)
                .map_err(|e| error(format!("invalid ZIP member: {e}")))?;
            let name = file
                .name()
                .map_err(|e| error(format!("invalid ZIP member name: {e}")))?
                .into_owned();
            if !valid_name(&name, file.is_dir()) {
                return Err(error(format!("unsafe ZIP member name: {name}")));
            }
            let mut data = Vec::new();
            file.read_to_end(&mut data)?;
            if parts.insert(name.clone(), data).is_some() {
                return Err(error(format!("duplicate ZIP member name: {name}")));
            }
        }
        Ok(Self { parts })
    }

    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &self.parts {
            let directory = name.ends_with('/');
            if !valid_name(name, directory) {
                return Err(error(format!("unsafe ZIP member name: {name}")));
            }
            if directory {
                if !data.is_empty() {
                    return Err(error("directory ZIP member contains data"));
                }
                writer
                    .add_directory(name, options)
                    .map_err(|e| error(format!("writing ZIP: {e}")))?;
            } else {
                writer
                    .start_file(name, options)
                    .map_err(|e| error(format!("writing ZIP: {e}")))?;
                writer.write_all(data)?;
            }
        }
        Ok(writer
            .finish()
            .map_err(|e| error(format!("finishing ZIP: {e}")))?
            .into_inner())
    }

    pub(crate) fn get(&self, name: &str) -> Option<&[u8]> {
        self.parts.get(name).map(Vec::as_slice)
    }

    pub(crate) fn text(&self, name: &str) -> Result<&str> {
        let bytes = self
            .get(name)
            .ok_or_else(|| error(format!("missing package part: {name}")))?;
        std::str::from_utf8(bytes).map_err(|e| error(format!("invalid UTF-8 in {name}: {e}")))
    }

    pub(crate) fn set(&mut self, name: impl Into<String>, bytes: impl Into<Vec<u8>>) {
        self.parts.insert(name.into(), bytes.into());
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.keys().map(String::as_str)
    }

    pub(crate) fn main_part(&self) -> Result<String> {
        let mut matches = self
            .relationships("")?
            .into_iter()
            .filter(|rel| rel.kind == OFFICE_DOCUMENT || rel.kind == STRICT_OFFICE_DOCUMENT);
        let rel = matches
            .next()
            .ok_or_else(|| error("missing office document relationship"))?;
        if matches.next().is_some() || rel.external {
            return Err(error("invalid office document relationship"));
        }
        resolve_target("", &rel.target)
    }

    pub(crate) fn relationships(&self, source: &str) -> Result<Vec<Relationship>> {
        let name = rels_name(source)?;
        if self.get(&name).is_none() {
            return Ok(Vec::new());
        }
        let document = parse_root(self.text(&name)?, RELS_NS, "Relationships")?;
        let mut ids = HashSet::new();
        let mut relationships = Vec::new();
        for node in document
            .root_element()
            .children()
            .filter(|node| node.is_element() && node.has_tag_name((RELS_NS, "Relationship")))
        {
            let id = attribute(node, "Id")?;
            if !ids.insert(id) {
                return Err(error(format!("duplicate relationship ID: {id}")));
            }
            let external = match node
                .attributes()
                .find(|attribute| {
                    attribute.namespace().is_none() && attribute.name() == "TargetMode"
                })
                .map(|attribute| attribute.value())
            {
                None | Some("Internal") => false,
                Some("External") => true,
                Some(_) => return Err(error("invalid relationship TargetMode")),
            };
            relationships.push(Relationship {
                id: id.to_owned(),
                kind: attribute(node, "Type")?.to_owned(),
                target: attribute(node, "Target")?.to_owned(),
                external,
            });
        }
        Ok(relationships)
    }

    pub(crate) fn add_relationship(
        &mut self,
        source: &str,
        kind: &str,
        target: &str,
    ) -> Result<String> {
        let name = rels_name(source)?;
        self.reject_case_collision(&name)?;
        self.reject_case_collision(MANIFEST)?;
        resolve_target(source, target)?;
        if kind.is_empty() {
            return Err(error("empty relationship type"));
        }
        let relationships = self.relationships(source)?;
        let ids: HashSet<&str> = relationships.iter().map(|rel| rel.id.as_str()).collect();
        let mut number = 1u64;
        let id = loop {
            let candidate = format!("rId{number}");
            if !ids.contains(candidate.as_str()) {
                break candidate;
            }
            number = number
                .checked_add(1)
                .ok_or_else(|| error("no relationship ID available"))?;
        };
        let record = format!(
            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"/>",
            id,
            escaped(kind)?,
            escaped(target)?
        );
        let xml = if self.get(&name).is_some() {
            self.text(&name)?
        } else {
            NEW_RELS
        };
        let updated = insert_record(xml, RELS_NS, "Relationships", &record)?;
        if self.get(MANIFEST).is_none() {
            self.set(MANIFEST, NEW_MANIFEST.as_bytes());
        }
        self.set(name, updated.into_bytes());
        Ok(id)
    }

    pub(crate) fn ensure_override(&mut self, part: &str, content_type: &str) -> Result<()> {
        self.reject_case_collision(MANIFEST)?;
        let part = part.strip_prefix('/').unwrap_or(part);
        if !valid_name(part, false) || content_type.is_empty() {
            return Err(error("invalid content type override"));
        }
        let part_name = format!("/{part}");
        let xml = if self.get(MANIFEST).is_some() {
            self.text(MANIFEST)?
        } else {
            NEW_MANIFEST
        };
        let document = parse_root(xml, TYPES_NS, "Types")?;
        let mut found = false;
        for node in document
            .root_element()
            .children()
            .filter(|node| node.is_element() && node.has_tag_name((TYPES_NS, "Override")))
        {
            if attribute(node, "PartName")?.eq_ignore_ascii_case(&part_name) {
                if found || attribute(node, "ContentType")? != content_type {
                    return Err(error(format!(
                        "conflicting content type override: {part_name}"
                    )));
                }
                found = true;
            }
        }
        if found {
            return Ok(());
        }
        let record = format!(
            "<Override PartName=\"{}\" ContentType=\"{}\"/>",
            escaped(&part_name)?,
            escaped(content_type)?
        );
        let updated = insert_record(xml, TYPES_NS, "Types", &record)?;
        self.set(MANIFEST, updated.into_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_round_trip_preserves_parts_and_directories() {
        let mut package = Package::default();
        package.set("word/", Vec::new());
        package.set("word/document.xml", b"<document/>".to_vec());
        package.set("media/raw.bin", vec![0, 255, 1]);
        let copy = Package::from_bytes(&package.to_bytes().unwrap()).unwrap();
        assert_eq!(
            copy.names().collect::<Vec<_>>(),
            vec!["media/raw.bin", "word/", "word/document.xml"]
        );
        assert_eq!(copy.get("media/raw.bin"), Some([0, 255, 1].as_slice()));
        assert_eq!(copy.text("word/document.xml").unwrap(), "<document/>");
        assert!(copy.text("media/raw.bin").is_err());
        assert!(copy.text("missing").is_err());
    }

    #[test]
    fn zip_rejects_duplicate_and_unsafe_names() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("aaa", options).unwrap();
        writer.write_all(b"one").unwrap();
        writer.start_file("bbb", options).unwrap();
        writer.write_all(b"two").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        for index in 0..bytes.len() - 2 {
            if &bytes[index..index + 3] == b"bbb" {
                bytes[index..index + 3].copy_from_slice(b"aaa");
            }
        }
        assert!(Package::from_bytes(&bytes).is_err());

        for name in [
            "../evil",
            "/absolute",
            "word/../evil",
            "word\\evil",
            "word/%2e%2e/evil",
        ] {
            let mut package = Package::default();
            package.set(name, b"data".to_vec());
            assert!(package.to_bytes().is_err(), "{name}");
        }
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file("../evil", options).unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        assert!(Package::from_bytes(&bytes).is_err());
    }

    #[test]
    fn relationships_create_manifest_choose_unique_id_and_resolve_main_part() {
        let mut package = Package::default();
        let id = package
            .add_relationship("", OFFICE_DOCUMENT, "word/document.xml")
            .unwrap();
        assert_eq!(id, "rId1");
        assert_eq!(package.main_part().unwrap(), "word/document.xml");
        let id = package
            .add_relationship("", "urn:test", "word/a.xml")
            .unwrap();
        assert_eq!(id, "rId2");
        let rels = package.relationships("").unwrap();
        assert_eq!(rels[1].kind, "urn:test");
        assert_eq!(rels[1].target, "word/a.xml");
        assert!(!rels[1].external);
        let manifest = package.text(MANIFEST).unwrap();
        assert!(manifest.contains("Extension=\"rels\""));
        assert!(manifest.contains("Extension=\"xml\""));
        assert_eq!(
            Package::from_bytes(&package.to_bytes().unwrap())
                .unwrap()
                .main_part()
                .unwrap(),
            "word/document.xml"
        );
    }

    #[test]
    fn relationship_insert_preserves_prefixed_xml_and_escapes_attributes() {
        let mut package = Package::default();
        let original = "<?xml version='1.0'?><r:Relationships xmlns:r='http://schemas.openxmlformats.org/package/2006/relationships'>\n<!-- keep --> <r:Relationship Id='rId2' Type='urn:old' Target='old.xml' TargetMode='External'/>\n</r:Relationships>\n";
        package.set("word/_rels/document.xml.rels", original.as_bytes());
        let id = package
            .add_relationship("word/document.xml", "urn:x&y", "a&b.xml")
            .unwrap();
        assert_eq!(id, "rId1");
        let updated = package.text("word/_rels/document.xml.rels").unwrap();
        assert_eq!(updated, original.replace("</r:Relationships>", "<r:Relationship Id=\"rId1\" Type=\"urn:x&amp;y\" Target=\"a&amp;b.xml\"/></r:Relationships>"));
        let rels = package.relationships("word/document.xml").unwrap();
        assert!(rels[0].external);
        assert_eq!(rels[1].kind, "urn:x&y");
        assert_eq!(rels[1].target, "a&b.xml");
    }

    #[test]
    fn self_closing_roots_expand_with_correct_namespace() {
        let mut package = Package::default();
        package.set("_rels/.rels", b"<r:Relationships xmlns:r='http://schemas.openxmlformats.org/package/2006/relationships' />".to_vec());
        package
            .add_relationship("", "urn:test", "word/document.xml")
            .unwrap();
        assert_eq!(package.relationships("").unwrap().len(), 1);
        assert!(
            package
                .text("_rels/.rels")
                .unwrap()
                .contains("<r:Relationship ")
        );
        package.set(
            MANIFEST,
            b"<t:Types xmlns:t='http://schemas.openxmlformats.org/package/2006/content-types'/>"
                .to_vec(),
        );
        package
            .ensure_override("word/document.xml", "application/test")
            .unwrap();
        let manifest = package.text(MANIFEST).unwrap();
        assert!(manifest.contains("<t:Override "));
        parse_root(manifest, TYPES_NS, "Types").unwrap();
    }

    #[test]
    fn overrides_preserve_existing_xml_and_reject_conflicts() {
        let mut package = Package::default();
        let original = "<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'>\n<!-- keep -->\n</Types>";
        package.set(MANIFEST, original.as_bytes());
        package
            .ensure_override("word/a.xml", "application/a&b")
            .unwrap();
        let updated = package.text(MANIFEST).unwrap().to_owned();
        assert_eq!(
            updated,
            original.replace(
                "</Types>",
                "<Override PartName=\"/word/a.xml\" ContentType=\"application/a&amp;b\"/></Types>"
            )
        );
        package
            .ensure_override("/word/a.xml", "application/a&b")
            .unwrap();
        assert_eq!(package.text(MANIFEST).unwrap(), updated);
        assert!(package.ensure_override("word/a.xml", "different").is_err());
        assert_eq!(package.text(MANIFEST).unwrap(), updated);

        let mut empty = Package::default();
        empty
            .ensure_override("word/a.xml", "application/test")
            .unwrap();
        assert!(empty.text(MANIFEST).unwrap().contains("Extension=\"rels\""));
    }

    #[test]
    fn rejects_malformed_or_conflicting_relationship_parts_without_overwriting() {
        let mut package = Package::default();
        for xml in [
            "<unrelated/>",
            "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='rId1' Type='t' Target='a'/><Relationship Id='rId1' Type='t' Target='b'/></Relationships>",
            "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='rId1' Type='t'/></Relationships>",
        ] {
            package.set("_rels/.rels", xml.as_bytes());
            assert!(package.add_relationship("", "t", "a").is_err());
            assert_eq!(package.text("_rels/.rels").unwrap(), xml);
        }
    }

    #[test]
    fn avoids_case_insensitive_collisions_and_namespaced_attributes() {
        let mut package = Package::default();
        package.set("_rels/.RELS", b"unrelated".to_vec());
        assert!(package.add_relationship("", "urn:test", "a.xml").is_err());
        assert!(package.get("_rels/.rels").is_none());
        assert_eq!(package.get("_rels/.RELS"), Some(b"unrelated".as_slice()));

        package.set("_rels/.rels", b"<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships' xmlns:x='urn:other'><Relationship x:Id='rId1' Type='t' Target='a'/></Relationships>".to_vec());
        assert!(package.relationships("").is_err());
        package.set(MANIFEST, b"<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'><Override PartName='/WORD/a.xml' ContentType='other'/></Types>".to_vec());
        assert!(package.ensure_override("word/a.xml", "new").is_err());
    }

    #[test]
    fn resolves_internal_targets_and_rejects_escapes() {
        assert_eq!(
            resolve_target("word/document.xml", "../customXml/item1.xml").unwrap(),
            "customXml/item1.xml"
        );
        assert_eq!(
            resolve_target("word/document.xml", "/word/media/a.png").unwrap(),
            "word/media/a.png"
        );
        assert_eq!(
            resolve_target("", "./word/document.xml").unwrap(),
            "word/document.xml"
        );
        for target in [
            "../../evil",
            "//evil",
            "a//b",
            "http://example.com",
            "a/%2e%2e/b",
            "a\\b",
            "a#frag",
        ] {
            assert!(
                resolve_target("word/document.xml", target).is_err(),
                "{target}"
            );
        }
        assert!(resolve_target("../document.xml", "a").is_err());
    }

    #[test]
    fn main_part_rejects_external_and_ambiguous_relationships() {
        let mut package = Package::default();
        let xml = format!(
            "<Relationships xmlns='{RELS_NS}'><Relationship Id='a' Type='{OFFICE_DOCUMENT}' Target='http://example.com' TargetMode='External'/></Relationships>"
        );
        package.set("_rels/.rels", xml.as_bytes());
        assert!(package.main_part().is_err());
        package.set("_rels/.rels", format!("<Relationships xmlns='{RELS_NS}'><Relationship Id='a' Type='{OFFICE_DOCUMENT}' Target='a'/><Relationship Id='b' Type='{OFFICE_DOCUMENT}' Target='b'/></Relationships>").into_bytes());
        assert!(package.main_part().is_err());
    }
}
