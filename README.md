# cmi-rs-docx

A Rust library for declaring Word documents, resolving content asynchronously,
and inspecting and editing existing `.docx` files. Authoring and editing use the
same paragraphs, runs, tables, and images.

```rust
use cmi_rs_docx::{Block, Document, Paragraph, Result, Section};

async fn minutes() -> Result<Vec<u8>> {
    let agenda = Block::deferred(async {
        // A child may fetch its own data and return another declaration.
        Ok(Paragraph::new("Review the budget").into())
    });
    Document::new()
        .title("Meeting minutes")
        .section(Section::new().block(Paragraph::heading(1, "Agenda")).block(agenda))
        .resolve().await?
        .to_bytes()
}
```

## Working with documents

- **Declare** a document when some of its content is supplied by futures. The
  caller selects the executor. Declaration order determines document order.
- **Use `Content`** when the data is already resolved. `to_bytes()` returns a
  DOCX in memory, `save(path)` writes it to a file, and `to_docx()` produces an
  editable document.
- **Open an existing package** with `Docx::open(path)` or
  `Docx::from_bytes(bytes)`. Use the body paragraph view for plain text and
  the block view when tables and their position matter. Save with
  `Docx::save(path)` or `Docx::to_bytes()`.

```rust
use cmi_rs_docx::{Docx, Error, Paragraph, Result};

async fn add_decision(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc = Docx::from_bytes(bytes)?;
    let heading = doc.find_body_paragraph(|p| p.text == "Decisions")?
        .ok_or_else(|| Error::message("missing Decisions heading"))?;
    doc.insert_block_after(&heading.handle, Paragraph::new("Motion approved."), None).await?;
    doc.to_bytes()
}
```

Paragraph handles belong to one open document. Text edits preserve handles;
after a structural insertion, look up the next insertion point again. Text
ranges count Unicode scalar values, not UTF-8 bytes. A package-wide
`replace_literal` edits the body and default headers/footers, including table
cells; use paragraph-specific operations for a narrower scope.

For an ordered group of insertions (for example a table followed by a
caption), build a `Sequence<Block>`, await `resolve_blocks()`, and pass the
result to `insert_before` or `insert_after` in a single edit.

Literal search visits supported paragraphs. It leaves opaque containers (such
as block-level content controls) intact, including any text inside them.
For adjacent vertical merges in a table, mark the first **visible** cell in
each group `VerticalMerge::Restart` after filtering optional rows.

Insertion currently targets a top-level body paragraph in a Transitional DOCX.
The editor keeps unsupported blocks as opaque XML and rejects text edits that
cross protected or unsupported inline markup. Inline image authoring currently
supports PNG. Word desktop display of comments in a header or footer has not
been verified.

The [annotated minutes example](examples/annotated_minutes.rs) writes a heading
and a review comment anchored to one word:

```sh
cargo run --example annotated_minutes -- minutes.docx
cargo run --example field_guide -- guide.docx
cargo run --example fill_template -- tests/fixtures/minutes-template.docx filled.docx '{{NAME}}' 'Zoë'
```

## Development

With `prek` and Rust Clippy installed, run `prek install` once to enable the
pre-commit hook. It runs Clippy on all Cargo targets when committing Rust or
Cargo changes and blocks the commit on lint warnings.

```sh
cargo test --locked
```

Fixtures and examples are local; building and testing do not require Word, a
Python installation, services, or sibling repositories. See [PLAN.md](PLAN.md)
for the design and [the consumer coverage matrix](docs/ctk-parity.md) for the
release acceptance criteria.
