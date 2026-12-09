use std::{
    future::{Future, poll_fn},
    sync::{Arc, Mutex},
    task::{Poll, Waker},
};

use cmi_rs_docx::{
    Block, BlockData, Cell, CellFormat, Child, Document, Error, Image, Inline, InlineData,
    Orientation, Paragraph, ParagraphStyle, Row, Run, RunFormat, Section, SectionProperties,
    Sequence, Style, Table, TableFormat,
};
use futures_executor::block_on;

#[test]
fn sibling_paragraphs_finish_in_reverse_order_but_resolve_in_declaration_order() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let first_events = events.clone();
    let second_events = events.clone();
    let (release_first, wait_for_second) = gate();

    let document = Document::new().section(
        Section::new()
            .block(Child::deferred(async move {
                wait_for_second.await;
                first_events.lock().unwrap().push("first");
                Ok(Paragraph::default()
                    .run(
                        Run::new(Child::deferred(async { Ok(String::from("nested")) }))
                            .format(RunFormat {
                                bold: Some(true),
                                ..RunFormat::default()
                            })
                            .comment("review"),
                    )
                    .run(" immediate")
                    .into())
            }))
            .block(Child::deferred(async move {
                second_events.lock().unwrap().push("second");
                release_first();
                Ok(Paragraph::new("second").into())
            })),
    );

    let content = resolve_with_poll_budget(document.resolve()).unwrap();
    assert_eq!(*events.lock().unwrap(), ["second", "first"]);
    let blocks = &content.sections[0].blocks;
    let BlockData::Paragraph(first) = &blocks[0] else {
        panic!("expected paragraph");
    };
    let InlineData::Text(run) = &first.inlines[0] else {
        panic!("expected text run");
    };
    assert_eq!(run.text, "nested");
    assert_eq!(run.format.bold, Some(true));
    assert_eq!(run.comment.as_deref(), Some("review"));
    assert_eq!(text(&blocks[0]), "nested immediate");
    assert_eq!(text(&blocks[1]), "second");
}

#[test]
fn conditions_skip_factories_and_polls_at_each_level() {
    let document = Document::new()
        .section(
            Section::new()
                .blocks(Sequence::lazy(|| panic!("section factory ran")))
                .when(false),
        )
        .section(Child::deferred(async { panic!("section future polled") }).when(false))
        .section(
            Section::new()
                .blocks(Sequence::lazy(|| panic!("disabled group ran")).when(false))
                .block(
                    Paragraph::default()
                        .inlines(Sequence::lazy(|| panic!("paragraph factory ran")))
                        .when(false),
                )
                .block(Block::deferred(async { panic!("block future polled") }).when(false))
                .block(Paragraph::new("kept").run(
                    Run::new(Child::deferred(async { panic!("text future polled") })).when(false),
                )),
        );

    let content = block_on(document.resolve()).unwrap();
    assert_eq!(content.sections.len(), 1);
    assert_eq!(content.sections[0].blocks.len(), 1);
    let BlockData::Paragraph(paragraph) = &content.sections[0].blocks[0] else {
        panic!("expected paragraph");
    };
    assert_eq!(paragraph.inlines.len(), 1);
    assert_eq!(text(&content.sections[0].blocks[0]), "kept");
}

#[test]
fn sections_rows_and_cells_make_progress_without_waiting_for_previous_siblings() {
    let (release_section, wait_for_section) = gate();
    let (release_row, wait_for_row) = gate();
    let (release_cell, wait_for_cell) = gate();
    let document = Document::new()
        .section(Child::deferred(async move {
            wait_for_section.await;
            Ok(Section::new().block(
                Table::new()
                    .row(Child::deferred(async move {
                        wait_for_row.await;
                        Ok(Row::new()
                            .cell(Child::deferred(async move {
                                wait_for_cell.await;
                                Ok(Cell::new()
                                    .format(CellFormat {
                                        grid_span: Some(2),
                                        ..Default::default()
                                    })
                                    .block(Paragraph::new("first cell")))
                            }))
                            .cell(Child::deferred(async move {
                                release_cell();
                                Ok(Cell::new().block(Paragraph::new("second cell")))
                            })))
                    }))
                    .row(Child::deferred(async move {
                        release_row();
                        Ok(Row::new().cell(Cell::new().block(Paragraph::new("second row"))))
                    }))
                    .format(TableFormat {
                        column_widths_twips: vec![720, 720, 1440],
                        ..Default::default()
                    }),
            ))
        }))
        .section(Child::deferred(async move {
            release_section();
            Ok(Section::new().block(Paragraph::new("second section")))
        }));

    let content = resolve_with_poll_budget(document.resolve()).unwrap();
    let BlockData::Table(table) = &content.sections[0].blocks[0] else {
        panic!("expected table");
    };
    assert_eq!(table.format.column_widths_twips, [720, 720, 1440]);
    assert_eq!(table.rows[0][0].format.grid_span, Some(2));
    assert_eq!(text(&table.rows[0][0].blocks[0]), "first cell");
    assert_eq!(text(&table.rows[0][1].blocks[0]), "second cell");
    assert_eq!(text(&table.rows[1][0].blocks[0]), "second row");
    assert_eq!(text(&content.sections[1].blocks[0]), "second section");
}

#[test]
fn nested_inline_siblings_resolve_concurrently_in_a_table() {
    let (release_run, wait_for_run) = gate();
    let nested = Table::new().row(
        Row::new().cell(
            Cell::new().block(
                Paragraph::new(Child::deferred(async move {
                    wait_for_run.await;
                    Ok(String::from("first "))
                }))
                .run(Run::new(Child::deferred(async move {
                    release_run();
                    Ok(String::from("second"))
                }))),
            ),
        ),
    );
    let outer = Block::from(Table::new().row(Row::new().cell(Cell::new().block(nested))));
    let BlockData::Table(outer) = resolve_with_poll_budget(outer.resolve()).unwrap().unwrap()
    else {
        panic!("expected outer table");
    };
    let BlockData::Table(nested) = &outer.rows[0][0].blocks[0] else {
        panic!("expected nested table");
    };
    assert_eq!(text(&nested.rows[0][0].blocks[0]), "first second");
}

#[test]
fn lazy_sequences_expand_in_place() {
    let calls = Arc::new(Mutex::new(0));
    let factory_calls = calls.clone();
    let section = Section::new()
        .block(Paragraph::new("before"))
        .blocks(Sequence::lazy(move || {
            *factory_calls.lock().unwrap() += 1;
            Sequence::new()
                .child(Paragraph::new("lazy immediate"))
                .child(Child::deferred(async {
                    Ok(Paragraph::new("lazy deferred").into())
                }))
        }))
        .block(Paragraph::new("after"));
    let resolution = Document::new().section(section).resolve();
    assert_eq!(*calls.lock().unwrap(), 0);
    let content = block_on(resolution).unwrap();
    assert_eq!(*calls.lock().unwrap(), 1);
    assert_eq!(
        content.sections[0]
            .blocks
            .iter()
            .map(text)
            .collect::<Vec<_>>(),
        ["before", "lazy immediate", "lazy deferred", "after"],
    );
}

#[test]
fn immediate_fallible_children_use_the_same_error_context() {
    let result: cmi_rs_docx::Result<Cell> = Err(Error::message("missing cell"));
    let error =
        block_on(Block::from(Table::new().row(Row::new().cell(result))).resolve()).unwrap_err();
    assert_eq!(error.to_string(), "block.row[0].cell[0]: missing cell");
}

#[test]
fn failed_text_reports_its_nested_declaration_path() {
    let failing = Table::new().row(Row::new().cell(Cell::new().block(Paragraph::default().run(
        Run::new(Child::deferred(async {
            Err(Error::message("lookup failed"))
        })),
    ))));
    let error = block_on(
        Document::new()
            .section(Section::new().block(failing))
            .resolve(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "section[0].block[0].row[0].cell[0].block[0].inline[0].text: lookup failed",
    );
}

#[test]
fn failed_header_factory_reports_its_position_before_filtering() {
    let header = Sequence::new()
        .child(Paragraph::new("omitted").when(false))
        .then(Sequence::try_lazy(|| Err(Error::message("no header"))));
    let error = block_on(
        Document::new()
            .section(Section::new().header(header))
            .resolve(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "section[0].header.block[1].sequence: no header"
    );
}

#[test]
fn standalone_blocks_use_the_same_resolution_for_insertions() {
    let block = Block::deferred(async { Ok(Paragraph::new("inserted").into()) });
    assert_eq!(
        text(&block_on(block.resolve()).unwrap().unwrap()),
        "inserted"
    );
    let omitted = Block::from(Paragraph::new("omitted").when(false));
    assert_eq!(block_on(omitted.resolve()).unwrap(), None);
    let error =
        block_on(Block::deferred(async { Err(Error::message("missing")) }).resolve()).unwrap_err();
    assert_eq!(error.to_string(), "block: missing");
}

#[test]
fn declarations_preserve_metadata_section_parts_and_rich_inlines() {
    let style = Style::Paragraph(ParagraphStyle {
        name: "Note".into(),
        ..Default::default()
    });
    let image = Image::png([1, 2, 3]);
    let section = Section::new()
        .properties(SectionProperties {
            orientation: Some(Orientation::Landscape),
            ..Default::default()
        })
        .header([Paragraph::new("header")])
        .footer(Sequence::new())
        .block(
            Paragraph::heading(2, "Title")
                .comment("paragraph review")
                .inline(image.clone())
                .inline(Inline::PageBreak),
        );
    let content = block_on(
        Document::new()
            .title("Report")
            .creator("Writer")
            .comment_author("Reviewer")
            .style(style.clone())
            .sections([section, Section::new()])
            .resolve(),
    )
    .unwrap();
    assert_eq!(content.title.as_deref(), Some("Report"));
    assert_eq!(content.creator.as_deref(), Some("Writer"));
    assert_eq!(content.comment_author.as_deref(), Some("Reviewer"));
    assert_eq!(content.styles, [style]);
    let section = &content.sections[0];
    assert_eq!(section.properties.orientation, Some(Orientation::Landscape));
    assert_eq!(text(&section.header.as_ref().unwrap()[0]), "header");
    assert_eq!(section.footer, Some(vec![]));
    assert_eq!(content.sections[1].footer, None);
    let BlockData::Paragraph(paragraph) = &section.blocks[0] else {
        panic!("expected paragraph");
    };
    assert_eq!(paragraph.format.heading, Some(2));
    assert_eq!(paragraph.comment.as_deref(), Some("paragraph review"));
    assert_eq!(
        paragraph.inlines[1..],
        [InlineData::Image(image), InlineData::PageBreak]
    );
}

fn text(block: &BlockData) -> String {
    let BlockData::Paragraph(paragraph) = block else {
        panic!("expected paragraph");
    };
    paragraph
        .inlines
        .iter()
        .map(|inline| match inline {
            InlineData::Text(run) => run.text.as_str(),
            _ => panic!("expected text run"),
        })
        .collect()
}

fn gate() -> (impl FnOnce(), impl Future<Output = ()>) {
    let state = Arc::new(Mutex::new((false, None::<Waker>)));
    let receiver = state.clone();
    (
        move || {
            let waker = {
                let mut state = state.lock().unwrap();
                state.0 = true;
                state.1.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        },
        poll_fn(move |cx| {
            let mut state = receiver.lock().unwrap();
            if state.0 {
                Poll::Ready(())
            } else {
                state.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }),
    )
}

fn resolve_with_poll_budget<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    // Gates need only sibling progress; a serial resolver would otherwise hang the test.
    let mut polls = 0;
    block_on(poll_fn(|cx| {
        polls += 1;
        assert!(polls <= 32, "siblings stopped making progress");
        let result = future.as_mut().poll(cx);
        if result.is_pending() {
            cx.waker().wake_by_ref();
        }
        result
    }))
}
