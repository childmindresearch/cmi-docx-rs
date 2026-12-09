use std::collections::HashMap;

use super::{
    assets::{linked_part, parent},
    format::{Builtin, paragraph_style, style_key},
    *,
};

pub(super) fn prepare(assets: &mut Assets<'_>, main: &str, blocks: &[BlockData]) -> Result<Styles> {
    let mut requests = Vec::new();
    collect(blocks, &mut requests)?;
    let mut styles = Styles::default();
    if requests.is_empty() {
        return Ok(styles);
    }

    let part = linked_part(assets.package, main, "styles")?;
    let mut imported = Imported::default();
    let document = part
        .as_deref()
        .map(|part| parse(assets.package.text(part)?, part))
        .transpose()?;
    if let Some(document) = &document {
        imported.read(document.root_element())?;
    }
    for (table, name) in requests {
        let map = if table {
            &mut styles.tables
        } else {
            &mut styles.paragraphs
        };
        let key = style_key(&name);
        if let std::collections::hash_map::Entry::Vacant(entry) = map.entry(key) {
            entry.insert(imported.resolve(table, &name)?);
        }
    }

    if imported.additions.is_empty() {
        return Ok(styles);
    }
    if let (Some(part), Some(document)) = (part, document) {
        let original = assets.package.text(&part)?;
        let xml = append_to_root(original, document.root_element(), &imported.additions)?;
        set_xml(assets.package, &part, xml)?;
    } else {
        let conventional = format!("{}styles.xml", parent(main));
        let part = if assets.reserve_part(&conventional) {
            conventional
        } else {
            assets.fresh_part(main, "", "styles", "xml")
        };
        set_xml(
            assets.package,
            &part,
            word_part("styles", &imported.additions),
        )?;
        assets
            .package
            .ensure_override(&part, &format!("{MIME}.styles+xml"))?;
        assets.link(main, "styles", &part)?;
    }
    Ok(styles)
}

fn collect(blocks: &[BlockData], requests: &mut Vec<(bool, String)>) -> Result<()> {
    for block in blocks {
        match block {
            BlockData::Paragraph(paragraph) => {
                if let Some(name) = paragraph_style(&paragraph.format)? {
                    requests.push((false, name));
                }
            }
            BlockData::Table(table) if table.rows.iter().any(|row| !row.is_empty()) => {
                if let Some(name) = &table.format.style {
                    requests.push((true, name.clone()));
                }
                for cell in table.rows.iter().flatten() {
                    collect(&cell.blocks, requests)?;
                }
            }
            BlockData::Table(_) => {}
        }
    }
    Ok(())
}

#[derive(Default)]
struct Imported {
    occupied: HashSet<String>,
    names: HashMap<(bool, String), String>,
    ids: HashMap<(bool, String), String>,
    bases: HashMap<(bool, String), String>,
    added: HashMap<(bool, String), String>,
    added_ids: HashSet<(bool, String)>,
    defaults: [bool; 2],
    checked: HashSet<(bool, String)>,
    additions: String,
}

impl Imported {
    fn read(&mut self, root: roxmltree::Node<'_, '_>) -> Result<()> {
        if !root.has_tag_name((W, "styles")) {
            return Err(Error::message("expected WordprocessingML styles root"));
        }
        for style in root
            .children()
            .filter(|node| node.has_tag_name((W, "style")))
        {
            let Some(id) = style.attribute((W, "styleId")).filter(|id| !id.is_empty()) else {
                continue;
            };
            self.occupied.insert(style_key(id));
            let table = match style.attribute((W, "type")) {
                Some("paragraph") => false,
                Some("table") => true,
                _ => continue,
            };
            self.ids
                .entry((table, style_key(id)))
                .or_insert_with(|| id.to_owned());
            self.defaults[usize::from(table)] |=
                matches!(style.attribute((W, "default")), Some("1" | "true" | "on"));
            for node in style.children() {
                let Some(value) = node.attribute((W, "val")) else {
                    continue;
                };
                if node.has_tag_name((W, "name")) {
                    self.names
                        .entry((table, style_key(value)))
                        .or_insert_with(|| id.to_owned());
                } else if node.has_tag_name((W, "aliases")) {
                    for alias in value
                        .split(',')
                        .map(str::trim)
                        .filter(|alias| !alias.is_empty())
                    {
                        self.names
                            .entry((table, style_key(alias)))
                            .or_insert_with(|| id.to_owned());
                    }
                } else if node.has_tag_name((W, "basedOn")) {
                    self.bases.insert((table, id.to_owned()), value.to_owned());
                }
            }
        }
        Ok(())
    }

    fn resolve(&mut self, table: bool, name: &str) -> Result<String> {
        let key = (table, style_key(name));
        let builtin = Builtin::find(table, &key.1);
        let existing = self
            .ids
            .get(&key)
            .or_else(|| self.names.get(&key))
            .or_else(|| {
                let builtin = builtin?;
                self.ids
                    .get(&(table, style_key(&builtin.id())))
                    .or_else(|| self.names.get(&(table, style_key(&builtin.name()))))
            });
        if let Some(id) = existing.cloned() {
            self.ensure_bases(table, &id)?;
            return Ok(id);
        }
        let builtin = builtin.ok_or_else(|| {
            Error::message(format!(
                "unknown {} style {name:?} in imported document",
                if table { "table" } else { "paragraph" }
            ))
        })?;
        let canonical = builtin.id();
        if let Some(id) = self.added.get(&(table, style_key(&canonical))) {
            return Ok(id.clone());
        }
        let id = if self.occupied.contains(&style_key(&canonical)) {
            (2..)
                .map(|suffix| format!("{canonical}{suffix}"))
                .find(|id| !self.occupied.contains(&style_key(id)))
                .expect("available style ID")
        } else {
            canonical
        };
        self.add(builtin, &id)?;
        Ok(id)
    }

    fn ensure_bases(&mut self, table: bool, id: &str) -> Result<()> {
        let mut id = id.to_owned();
        while self.checked.insert((table, id.clone())) {
            let Some(base) = self.bases.get(&(table, id)).cloned() else {
                break;
            };
            let key = style_key(&base);
            if self.ids.get(&(table, key.clone())) == Some(&base) {
                id = base;
            } else {
                if self.added_ids.contains(&(table, base.clone())) {
                    break;
                }
                // Preserve imported XML. Only repair missing built-ins whose exact IDs
                // can satisfy the existing reference without shadowing another definition.
                if let Some(builtin) =
                    Builtin::find(table, &key).filter(|builtin| style_key(&builtin.id()) == key)
                {
                    if self.occupied.contains(&key) {
                        return Err(Error::message(format!(
                            "cannot supply missing base style {base:?}: ID already in use"
                        )));
                    }
                    self.add(builtin, &base)?;
                }
                break;
            }
        }
        Ok(())
    }

    fn add(&mut self, builtin: Builtin, id: &str) -> Result<()> {
        let table = builtin.is_table();
        self.occupied.insert(style_key(id));
        self.added_ids.insert((table, id.to_owned()));
        self.added
            .entry((table, style_key(&builtin.id())))
            .or_insert_with(|| id.to_owned());
        let base = builtin
            .base()
            .map(|base| self.resolve(table, &base.name()))
            .transpose()?;
        let default = base.is_none() && !self.defaults[usize::from(table)];
        self.defaults[usize::from(table)] |= default;
        builtin.write(&mut self.additions, id, base.as_deref(), default, true);
        Ok(())
    }
}
