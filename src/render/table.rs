use super::{format::rgb, *};

impl Renderer<'_> {
    pub(super) fn table(
        &mut self,
        out: &mut String,
        source: &str,
        table: &TableData,
    ) -> Result<()> {
        let rows = table.rows.iter().filter(|row| !row.is_empty());
        let occupied = rows
            .clone()
            .map(|row| {
                row.iter().try_fold(0, |sum: u32, cell| {
                    let span = cell.format.grid_span.unwrap_or(1);
                    if span == 0 {
                        return Err(Error::message("table cell grid span must be positive"));
                    }
                    sum.checked_add(span)
                        .ok_or_else(|| Error::message("table row grid span overflow"))
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let columns = occupied.iter().copied().max().unwrap_or_default() as usize;
        if columns == 0 {
            return Ok(());
        }
        let widths = &table.format.column_widths_twips;
        if !widths.is_empty() && widths.len() < columns {
            return Err(Error::message(format!(
                "table grid declares {} widths, but a row spans {columns} columns",
                widths.len()
            )));
        }
        let fixed = !widths.is_empty();
        let total_columns = columns.max(widths.len());
        let table_width: u64 = widths.iter().map(|&width| u64::from(width)).sum();
        write!(out, "<w:tbl{}><w:tblPr>", self.namespaces()).unwrap();
        if let Some(style) = &table.format.style {
            write!(
                out,
                "<w:tblStyle w:val=\"{}\"/>",
                escape(&self.styles.table_id(style))
            )
            .unwrap();
        }
        let width_type = if fixed { "dxa" } else { "auto" };
        write!(
            out,
            "<w:tblW w:w=\"{table_width}\" w:type=\"{width_type}\"/>"
        )
        .unwrap();
        borders(out, "tblBorders", &table.format.borders);
        if fixed {
            out.push_str("<w:tblLayout w:type=\"fixed\"/>");
        }
        if table.format.style.is_some() {
            out.push_str(concat!(
                "<w:tblLook w:val=\"06A0\" w:firstRow=\"1\" w:firstColumn=\"1\" ",
                "w:lastRow=\"0\" w:lastColumn=\"0\" w:noHBand=\"1\" w:noVBand=\"1\"/>"
            ));
        }
        out.push_str("</w:tblPr><w:tblGrid>");
        for index in 0..total_columns {
            let width = widths.get(index).copied().unwrap_or(1440);
            write!(out, "<w:gridCol w:w=\"{width}\"/>").unwrap();
        }
        out.push_str("</w:tblGrid>");

        let mut previous_merges = HashSet::new();
        for (row, occupied) in rows.zip(occupied) {
            out.push_str("<w:tr>");
            if total_columns > occupied as usize {
                let missing = total_columns - occupied as usize;
                write!(out, "<w:trPr><w:gridAfter w:val=\"{missing}\"/></w:trPr>").unwrap();
            }
            let mut column = 0;
            let mut merges = HashSet::new();
            for cell in row {
                let span = cell.format.grid_span.unwrap_or(1) as usize;
                let width: Option<u64> = fixed.then(|| {
                    widths[column..column + span]
                        .iter()
                        .map(|&width| u64::from(width))
                        .sum()
                });
                let merge = cell.format.vertical_merge.map(|merge| {
                    let region = (column, span);
                    merges.insert(region);
                    // A previously declared restart row may have been omitted during resolution.
                    if previous_merges.contains(&region) {
                        merge
                    } else {
                        VerticalMerge::Restart
                    }
                });
                self.cell(out, source, cell, width, span, merge)?;
                column += span;
            }
            previous_merges = merges;
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        Ok(())
    }

    fn cell(
        &mut self,
        out: &mut String,
        source: &str,
        cell: &CellData,
        width: Option<u64>,
        span: usize,
        merge: Option<VerticalMerge>,
    ) -> Result<()> {
        out.push_str("<w:tc><w:tcPr>");
        if let Some(width) = width {
            write!(out, "<w:tcW w:w=\"{width}\" w:type=\"dxa\"/>").unwrap();
        }
        if span > 1 {
            write!(out, "<w:gridSpan w:val=\"{span}\"/>").unwrap();
        }
        if let Some(merge) = merge {
            let value = match merge {
                VerticalMerge::Restart => "restart",
                VerticalMerge::Continue => "continue",
            };
            write!(out, "<w:vMerge w:val=\"{value}\"/>").unwrap();
        }
        borders(out, "tcBorders", &cell.format.borders);
        if let Some(shading) = cell.format.shading {
            write!(
                out,
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
                rgb(shading)
            )
            .unwrap();
        }
        if let Some(alignment) = cell.format.vertical_alignment {
            let value = match alignment {
                VerticalAlignment::Top => "top",
                VerticalAlignment::Center => "center",
                VerticalAlignment::Bottom => "bottom",
            };
            write!(out, "<w:vAlign w:val=\"{value}\"/>").unwrap();
        }
        out.push_str("</w:tcPr>");
        self.blocks(out, source, &cell.blocks)?;
        if !matches!(cell.blocks.last(), Some(BlockData::Paragraph(_))) {
            out.push_str("<w:p/>");
        }
        out.push_str("</w:tc>");
        Ok(())
    }
}

fn borders(out: &mut String, element: &str, borders: &[Border]) {
    if borders.is_empty() {
        return;
    }
    write!(out, "<w:{element}>").unwrap();
    for (side, tag) in [
        (BorderSide::Top, "top"),
        (BorderSide::Left, "left"),
        (BorderSide::Bottom, "bottom"),
        (BorderSide::Right, "right"),
        (BorderSide::InsideHorizontal, "insideH"),
        (BorderSide::InsideVertical, "insideV"),
    ] {
        if let Some(border) = borders.iter().rfind(|border| border.side == side) {
            let size = border.size_eighth_points.unwrap_or(4);
            let color = border.color.map_or_else(|| "auto".into(), rgb);
            write!(
                out,
                "<w:{tag} w:val=\"single\" w:sz=\"{size}\" w:color=\"{color}\"/>"
            )
            .unwrap();
        }
    }
    write!(out, "</w:{element}>").unwrap();
}
