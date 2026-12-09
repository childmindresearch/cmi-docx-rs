use std::io::{Cursor, Write};

use cmi_docx_rs::Docx;

const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const CORE_REL: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const CORE: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

fn fixture(extra_rels: &str, extras: &[(&str, &str)], manifest_extra: &str) -> Docx {
    let rels = format!(
        "<r:Relationships xmlns:r='{RELS}'><r:Relationship Id='doc' Type='{OFFICE}' Target='word/document.xml'/>{extra_rels}</r:Relationships>"
    );
    let manifest = format!(
        "<t:Types xmlns:t='{TYPES}'><t:Default Extension='xml' ContentType='application/xml'/>{manifest_extra}</t:Types>"
    );
    let main = "<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:body/></w:document>";
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, value) in [
        ("_rels/.rels", rels.as_str()),
        ("[Content_Types].xml", manifest.as_str()),
        ("word/document.xml", main),
    ]
    .into_iter()
    .chain(extras.iter().copied())
    {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(value.as_bytes()).unwrap();
    }
    Docx::from_bytes(&zip.finish().unwrap().into_inner()).unwrap()
}

fn core_rel(target: &str) -> String {
    format!("<r:Relationship Id='core' Type='{CORE_REL}' Target='{target}'/>")
}

fn text<'a>(doc: &'a Docx, name: &str) -> &'a str {
    std::str::from_utf8(doc.part(name).unwrap()).unwrap()
}

fn snapshot(doc: &Docx) -> Vec<(String, Vec<u8>)> {
    doc.part_names()
        .map(|name| (name.to_owned(), doc.part(name).unwrap().to_vec()))
        .collect()
}

#[test]
fn edits_existing_custom_part_preserving_other_properties_and_parts() {
    let original = format!(
        "<?xml version='1.0'?><p:coreProperties xmlns:p='{CORE}' xmlns:d='{DC}' xmlns:x='urn:x' x:attr='keep'><d:title x:attr='a&gt;b'>Old &amp; title</d:title><!--keep--><d:creator xml:lang='nl'/><p:keywords>untouched</p:keywords></p:coreProperties>"
    );
    let mut doc = fixture(
        &core_rel("/custom/metadata.xml"),
        &[
            ("custom/metadata.xml", &original),
            ("custom/other.xml", "unrelated"),
        ],
        "",
    );
    assert_eq!(doc.title().unwrap().as_deref(), Some("Old & title"));
    assert_eq!(doc.creator().unwrap().as_deref(), Some(""));
    let rels = text(&doc, "_rels/.rels").to_owned();
    let manifest = text(&doc, "[Content_Types].xml").to_owned();
    doc.set_title("New <&>\r\n😀").unwrap();
    doc.set_creator("Zoë & Co").unwrap();
    let doc = Docx::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    assert_eq!(doc.title().unwrap().as_deref(), Some("New <&>\r\n😀"));
    assert_eq!(doc.creator().unwrap().as_deref(), Some("Zoë & Co"));
    let updated = text(&doc, "custom/metadata.xml");
    assert_eq!(
        updated,
        original
            .replace("Old &amp; title", "New &lt;&amp;&gt;&#xD;\n😀")
            .replace(
                "<d:creator xml:lang='nl'/>",
                "<d:creator xml:lang='nl'>Zoë &amp; Co</d:creator>"
            )
    );
    assert_eq!(text(&doc, "_rels/.rels"), rels);
    assert_eq!(text(&doc, "[Content_Types].xml"), manifest);
    assert_eq!(text(&doc, "custom/other.xml"), "unrelated");
}

#[test]
fn creates_core_part_without_clobbering_parts_or_reserved_names() {
    let reserved = "<t:Override PartName='/docProps/core1.xml' ContentType='application/other'/>";
    let mut doc = fixture("", &[("docProps/CORE.xml", "unrelated")], reserved);
    assert_eq!(doc.title().unwrap(), None);
    assert_eq!(doc.creator().unwrap(), None);
    doc.set_creator("author").unwrap();
    doc.set_title("report").unwrap();
    assert_eq!(text(&doc, "docProps/CORE.xml"), "unrelated");
    let rels = roxmltree::Document::parse(text(&doc, "_rels/.rels")).unwrap();
    let rel = rels
        .descendants()
        .find(|n| n.attribute("Type") == Some(CORE_REL))
        .unwrap();
    assert_eq!(rel.attribute("Target"), Some("docProps/core2.xml"));
    let types = roxmltree::Document::parse(text(&doc, "[Content_Types].xml")).unwrap();
    assert!(
        types
            .descendants()
            .any(|n| n.has_tag_name((TYPES, "Override"))
                && n.attribute("PartName") == Some("/docProps/core2.xml")
                && n.attribute("ContentType")
                    == Some("application/vnd.openxmlformats-package.core-properties+xml"))
    );
    let core = roxmltree::Document::parse(text(&doc, "docProps/core2.xml")).unwrap();
    assert!(
        core.descendants()
            .any(|n| n.has_tag_name((DC, "creator")) && n.text() == Some("author"))
    );
    assert!(
        core.descendants()
            .any(|n| n.has_tag_name((DC, "title")) && n.text() == Some("report"))
    );
    let reopened = Docx::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    assert_eq!(reopened.creator().unwrap().as_deref(), Some("author"));
    assert_eq!(reopened.title().unwrap().as_deref(), Some("report"));
}

#[test]
fn inserts_into_self_closing_prefixed_root_and_preserves_attributes() {
    let original = format!("<p:coreProperties xmlns:p='{CORE}' marker='a&gt;b' />");
    let mut doc = fixture(
        &core_rel("metadata.xml"),
        &[("metadata.xml", &original)],
        "",
    );
    doc.set_title("x").unwrap();
    assert_eq!(
        text(&doc, "metadata.xml"),
        original.replace(
            "/>",
            &format!("><dc:title xmlns:dc=\"{DC}\">x</dc:title></p:coreProperties>")
        )
    );
    assert_eq!(doc.title().unwrap().as_deref(), Some("x"));
}

#[test]
fn rejects_invalid_values_and_malformed_metadata_atomically() {
    let cases = [
        format!(
            "<p:coreProperties xmlns:p='{CORE}' xmlns:d='{DC}'><d:title>A</d:title><d:title>B</d:title></p:coreProperties>"
        ),
        format!(
            "<p:coreProperties xmlns:p='{CORE}' xmlns:d='{DC}'><d:creator><b/></d:creator></p:coreProperties>"
        ),
        "<wrong/>".to_owned(),
        "<broken".to_owned(),
    ];
    for xml in cases {
        let mut doc = fixture(&core_rel("core.xml"), &[("core.xml", &xml)], "");
        let before = snapshot(&doc);
        assert!(doc.title().is_err());
        assert!(doc.set_creator("new").is_err());
        assert_eq!(snapshot(&doc), before);
    }
    let mut doc = fixture("", &[], "");
    let before = snapshot(&doc);
    assert!(doc.set_title("bad\u{0}").is_err());
    assert_eq!(snapshot(&doc), before);
    doc.set_creator("ok").unwrap();
    let before = snapshot(&doc);
    assert!(doc.set_creator("bad\u{1}").is_err());
    assert_eq!(snapshot(&doc), before);
}

#[test]
fn rejects_ambiguous_external_and_missing_relationship_targets() {
    let external = format!(
        "<r:Relationship Id='core' Type='{CORE_REL}' Target='https://example.com' TargetMode='External'/>"
    );
    let duplicate = format!(
        "{}<r:Relationship Id='core2' Type='{CORE_REL}' Target='two.xml'/>",
        core_rel("one.xml")
    );
    for rels in [
        external,
        duplicate,
        core_rel("missing.xml"),
        core_rel("../escape.xml"),
    ] {
        let mut doc = fixture(&rels, &[], "");
        let before = snapshot(&doc);
        assert!(doc.creator().is_err());
        assert!(doc.set_title("new").is_err());
        assert_eq!(snapshot(&doc), before);
    }
}

#[test]
fn rejects_invalid_manifest_without_partial_creation() {
    let mut doc = fixture("", &[], "<t:Override ContentType='other'/>");
    let before = snapshot(&doc);
    assert!(doc.set_title("new").is_err());
    assert_eq!(snapshot(&doc), before);
}
