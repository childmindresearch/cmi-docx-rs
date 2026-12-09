//! Typed declarations for new documents and edits. Building a declaration does not run it.
//!
//! ```
//! use cmi_docx_rs::{Block, Child, Document, Paragraph, Result, Section, Sequence};
//!
//! fn report_section() -> Section {
//!     Section::new()
//!         .block(Paragraph::heading(1, "Results"))
//!         .blocks(Sequence::lazy(|| {
//!             Sequence::new().child(Child::deferred(async {
//!                 Ok(Block::from(Paragraph::new("Computed result")))
//!             }))
//!         }))
//! }
//!
//! async fn report() -> Result<()> {
//!     let content = Document::new().section(report_section()).resolve().await?;
//!     assert_eq!(content.sections[0].blocks.len(), 2);
//!     Ok(())
//! }
//! ```

use std::future::Future;

use futures_util::future::{BoxFuture, try_join_all, try_join3};

use crate::{
    BlockData, CellData, CellFormat, Content, Error, Image, InlineData, ParagraphData,
    ParagraphFormat, Result, RunData, RunFormat, SectionData, SectionProperties, Style, TableData,
    TableFormat,
};

enum Source<T> {
    Immediate(Result<T>),
    Deferred(BoxFuture<'static, Result<T>>),
}

/// An immediate or deferred value at a child position.
///
/// Deferred inputs own their captures and are polled by the enclosing resolution, not spawned.
pub struct Child<T>(Option<Source<T>>);

impl<T> Child<T> {
    pub fn ready(value: T) -> Self {
        Self::fallible(Ok(value))
    }

    pub fn fallible(value: Result<T>) -> Self {
        Self(Some(Source::Immediate(value)))
    }

    pub fn deferred(future: impl Future<Output = Result<T>> + Send + 'static) -> Self {
        Self(Some(Source::Deferred(Box::pin(future))))
    }

    /// Omit this child when `condition` is false, without polling its future.
    pub fn when(self, condition: bool) -> Self {
        if condition { self } else { Self(None) }
    }

    async fn value(self, path: &str) -> Result<Option<T>> {
        let value = match self.0 {
            None => return Ok(None),
            Some(Source::Immediate(value)) => value,
            Some(Source::Deferred(future)) => future.await,
        };
        value.map(Some).map_err(|error| at_path(path, error))
    }
}

impl<T> From<T> for Child<T> {
    fn from(value: T) -> Self {
        Self::ready(value)
    }
}

impl<T> From<Result<T>> for Child<T> {
    fn from(value: Result<T>) -> Self {
        Self::fallible(value)
    }
}

impl From<&str> for Child<String> {
    fn from(text: &str) -> Self {
        Self::ready(text.to_owned())
    }
}

enum Entry<T> {
    Child(Child<T>),
    Factory(Box<dyn FnOnce() -> Result<Sequence<T>> + Send>),
}

/// Ordered children, including groups generated lazily at resolution time.
pub struct Sequence<T> {
    entries: Vec<Entry<T>>,
}

impl Sequence<Block> {
    /// Resolve a group for insertion without wrapping it in a document or section.
    pub async fn resolve_blocks(self) -> Result<Vec<BlockData>> {
        self.resolve("", "block").await
    }
}

impl<T> Default for Sequence<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> Sequence<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Generate a group only when its containing component is resolved.
    pub fn lazy(factory: impl FnOnce() -> Self + Send + 'static) -> Self {
        Self::try_lazy(move || Ok(factory()))
    }

    pub fn try_lazy(factory: impl FnOnce() -> Result<Self> + Send + 'static) -> Self {
        Self {
            entries: vec![Entry::Factory(Box::new(factory))],
        }
    }

    pub fn child(mut self, child: impl Into<Child<T>>) -> Self {
        self.push(child);
        self
    }

    pub fn then(mut self, sequence: impl Into<Self>) -> Self {
        self.append(sequence);
        self
    }

    /// Omit the whole sequence without invoking any of its factories.
    pub fn when(self, condition: bool) -> Self {
        if condition { self } else { Self::default() }
    }

    fn push(&mut self, child: impl Into<Child<T>>) {
        self.entries.push(Entry::Child(child.into()));
    }

    fn append(&mut self, sequence: impl Into<Self>) {
        self.entries.extend(sequence.into().entries);
    }

    fn expand(self, children: &mut Vec<Child<T>>, path: &str, kind: &str) -> Result<()> {
        for entry in self.entries {
            match entry {
                Entry::Child(child) => children.push(child),
                Entry::Factory(factory) => {
                    let group = factory().map_err(|error| {
                        at_path(
                            &format!("{}.sequence", indexed(path, kind, children.len())),
                            error,
                        )
                    })?;
                    group.expand(children, path, kind)?;
                }
            }
        }
        Ok(())
    }
}

impl<T, U: Into<Child<T>>> FromIterator<U> for Sequence<T> {
    fn from_iter<I: IntoIterator<Item = U>>(iter: I) -> Self {
        Self {
            entries: iter
                .into_iter()
                .map(|value| Entry::Child(value.into()))
                .collect(),
        }
    }
}

impl<T, U: Into<Child<T>>, const N: usize> From<[U; N]> for Sequence<T> {
    fn from(values: [U; N]) -> Self {
        values.into_iter().collect()
    }
}

impl<T, U: Into<Child<T>>> From<Vec<U>> for Sequence<T> {
    fn from(values: Vec<U>) -> Self {
        values.into_iter().collect()
    }
}

trait Resolve: Send {
    type Data: Send;

    fn resolve_at(self, path: String) -> impl Future<Output = Result<Option<Self::Data>>> + Send;
}

impl<T> Sequence<T> {
    async fn resolve(self, path: &str, kind: &str) -> Result<Vec<T::Data>>
    where
        T: Resolve,
    {
        let mut children = Vec::new();
        self.expand(&mut children, path, kind)?;
        let siblings = children
            .into_iter()
            .enumerate()
            .map(|(index, child)| async move {
                let path = indexed(path, kind, index);
                match child.value(&path).await? {
                    Some(value) => value.resolve_at(path).await,
                    None => Ok(None),
                }
            });
        Ok(try_join_all(siblings)
            .await?
            .into_iter()
            .flatten()
            .collect())
    }
}

fn indexed(path: &str, kind: &str, index: usize) -> String {
    if path.is_empty() {
        format!("{kind}[{index}]")
    } else {
        format!("{path}.{kind}[{index}]")
    }
}

fn at_path(path: &str, error: Error) -> Error {
    Error::message(format!("{path}: {error}"))
}

/// A document declaration. Await [`Document::resolve`] before serialization.
#[derive(Default)]
pub struct Document {
    title: Option<String>,
    creator: Option<String>,
    comment_author: Option<String>,
    styles: Vec<Style>,
    sections: Sequence<Section>,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn creator(mut self, creator: impl Into<String>) -> Self {
        self.creator = Some(creator.into());
        self
    }

    pub fn comment_author(mut self, author: impl Into<String>) -> Self {
        self.comment_author = Some(author.into());
        self
    }

    pub fn style(mut self, style: Style) -> Self {
        self.styles.push(style);
        self
    }

    pub fn section(mut self, section: impl Into<Child<Section>>) -> Self {
        self.sections.push(section);
        self
    }

    pub fn sections(mut self, sections: impl Into<Sequence<Section>>) -> Self {
        self.sections.append(sections);
        self
    }

    /// Resolve children concurrently and return content in declaration order.
    ///
    /// Errors name a zero-based declaration path, expanded after lazy groups and before
    /// filtering omitted children. On error, no partial content is returned.
    pub async fn resolve(self) -> Result<Content> {
        Ok(Content {
            title: self.title,
            creator: self.creator,
            comment_author: self.comment_author,
            styles: self.styles,
            sections: self.sections.resolve("", "section").await?,
        })
    }
}

#[derive(Default)]
pub struct Section {
    omitted: bool,
    properties: SectionProperties,
    header: Option<Sequence<Block>>,
    footer: Option<Sequence<Block>>,
    blocks: Sequence<Block>,
}

impl Section {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn when(mut self, condition: bool) -> Self {
        self.omitted |= !condition;
        self
    }

    pub fn properties(mut self, properties: SectionProperties) -> Self {
        self.properties = properties;
        self
    }

    /// Set a local header instead of inheriting the previous section's header.
    pub fn header(mut self, blocks: impl Into<Sequence<Block>>) -> Self {
        self.header = Some(blocks.into());
        self
    }

    /// Set a local footer instead of inheriting the previous section's footer.
    pub fn footer(mut self, blocks: impl Into<Sequence<Block>>) -> Self {
        self.footer = Some(blocks.into());
        self
    }

    pub fn block(mut self, block: impl Into<Child<Block>>) -> Self {
        self.blocks.push(block);
        self
    }

    pub fn blocks(mut self, blocks: impl Into<Sequence<Block>>) -> Self {
        self.blocks.append(blocks);
        self
    }
}

impl Resolve for Section {
    type Data = SectionData;

    async fn resolve_at(self, path: String) -> Result<Option<SectionData>> {
        if self.omitted {
            return Ok(None);
        }
        async fn resolve_part(
            part: Option<Sequence<Block>>,
            path: String,
        ) -> Result<Option<Vec<BlockData>>> {
            match part {
                Some(blocks) => Ok(Some(blocks.resolve(&path, "block").await?)),
                None => Ok(None),
            }
        }
        let (blocks, header, footer) = try_join3(
            self.blocks.resolve(&path, "block"),
            resolve_part(self.header, format!("{path}.header")),
            resolve_part(self.footer, format!("{path}.footer")),
        )
        .await?;
        Ok(Some(SectionData {
            properties: self.properties,
            header,
            footer,
            blocks,
        }))
    }
}

enum BlockKind {
    Paragraph(Paragraph),
    Table(Table),
    Deferred(BoxFuture<'static, Result<Block>>),
}

/// A paragraph or table that can also be resolved on its own for an edit.
pub struct Block(Option<BlockKind>);

impl Block {
    pub fn deferred(future: impl Future<Output = Result<Self>> + Send + 'static) -> Self {
        Self(Some(BlockKind::Deferred(Box::pin(future))))
    }

    pub fn when(self, condition: bool) -> Self {
        if condition { self } else { Self(None) }
    }

    pub async fn resolve(self) -> Result<Option<BlockData>> {
        self.resolve_block("block".into()).await
    }

    // Box this boundary because tables may contain more blocks.
    fn resolve_block(self, path: String) -> BoxFuture<'static, Result<Option<BlockData>>> {
        Box::pin(async move {
            let mut block = self;
            loop {
                match block.0 {
                    None => return Ok(None),
                    Some(BlockKind::Paragraph(paragraph)) => {
                        return Ok(paragraph.resolve_at(path).await?.map(BlockData::Paragraph));
                    }
                    Some(BlockKind::Table(table)) => {
                        return Ok(table.resolve_at(path).await?.map(BlockData::Table));
                    }
                    Some(BlockKind::Deferred(future)) => {
                        block = future.await.map_err(|error| at_path(&path, error))?;
                    }
                }
            }
        })
    }
}

impl Resolve for Block {
    type Data = BlockData;

    fn resolve_at(self, path: String) -> impl Future<Output = Result<Option<BlockData>>> + Send {
        self.resolve_block(path)
    }
}

/// A paragraph containing text runs, images, and page breaks.
#[derive(Default)]
pub struct Paragraph {
    omitted: bool,
    format: ParagraphFormat,
    comment: Option<String>,
    inlines: Sequence<Inline>,
}

impl Paragraph {
    pub fn new(text: impl Into<Child<String>>) -> Self {
        Self::default().run(Run::new(text))
    }

    pub fn heading(level: u8, text: impl Into<Child<String>>) -> Self {
        Self::new(text).format(ParagraphFormat {
            heading: Some(level),
            ..Default::default()
        })
    }

    pub fn when(mut self, condition: bool) -> Self {
        self.omitted |= !condition;
        self
    }

    pub fn format(mut self, format: ParagraphFormat) -> Self {
        self.format = format;
        self
    }

    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }

    pub fn run(self, run: impl Into<Child<Inline>>) -> Self {
        self.inline(run)
    }

    pub fn inline(mut self, inline: impl Into<Child<Inline>>) -> Self {
        self.inlines.push(inline);
        self
    }

    pub fn inlines(mut self, inlines: impl Into<Sequence<Inline>>) -> Self {
        self.inlines.append(inlines);
        self
    }
}

impl Resolve for Paragraph {
    type Data = ParagraphData;

    async fn resolve_at(self, path: String) -> Result<Option<ParagraphData>> {
        if self.omitted {
            return Ok(None);
        }
        Ok(Some(ParagraphData {
            format: self.format,
            comment: self.comment,
            inlines: self.inlines.resolve(&path, "inline").await?,
        }))
    }
}

impl From<Paragraph> for Block {
    fn from(value: Paragraph) -> Self {
        Self(Some(BlockKind::Paragraph(value)))
    }
}

impl From<Paragraph> for Child<Block> {
    fn from(value: Paragraph) -> Self {
        Self::ready(value.into())
    }
}

pub enum Inline {
    Run(Run),
    Image(Image),
    PageBreak,
}

impl Resolve for Inline {
    type Data = InlineData;

    async fn resolve_at(self, path: String) -> Result<Option<InlineData>> {
        match self {
            Self::Run(run) => Ok(run.resolve_at(path).await?.map(InlineData::Text)),
            Self::Image(image) => Ok(Some(InlineData::Image(image))),
            Self::PageBreak => Ok(Some(InlineData::PageBreak)),
        }
    }
}

pub struct Run {
    text: Child<String>,
    format: RunFormat,
    comment: Option<String>,
}

impl Run {
    pub fn new(text: impl Into<Child<String>>) -> Self {
        Self {
            text: text.into(),
            format: RunFormat::default(),
            comment: None,
        }
    }

    pub fn when(mut self, condition: bool) -> Self {
        self.text = self.text.when(condition);
        self
    }

    pub fn format(mut self, format: RunFormat) -> Self {
        self.format = format;
        self
    }

    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }
}

impl Resolve for Run {
    type Data = RunData;

    async fn resolve_at(self, path: String) -> Result<Option<RunData>> {
        Ok(self
            .text
            .value(&format!("{path}.text"))
            .await?
            .map(|text| RunData {
                text,
                format: self.format,
                comment: self.comment,
            }))
    }
}

impl From<Run> for Inline {
    fn from(run: Run) -> Self {
        Self::Run(run)
    }
}

impl From<Run> for Child<Inline> {
    fn from(run: Run) -> Self {
        Self::ready(run.into())
    }
}

impl From<&str> for Child<Inline> {
    fn from(text: &str) -> Self {
        Run::new(text).into()
    }
}

impl From<String> for Child<Inline> {
    fn from(text: String) -> Self {
        Run::new(text).into()
    }
}

impl From<Image> for Child<Inline> {
    fn from(image: Image) -> Self {
        Self::ready(Inline::Image(image))
    }
}

#[derive(Default)]
pub struct Table {
    format: TableFormat,
    rows: Sequence<Row>,
}

impl Table {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn format(mut self, format: TableFormat) -> Self {
        self.format = format;
        self
    }

    pub fn row(mut self, row: impl Into<Child<Row>>) -> Self {
        self.rows.push(row);
        self
    }

    pub fn rows(mut self, rows: impl Into<Sequence<Row>>) -> Self {
        self.rows.append(rows);
        self
    }
}

impl Resolve for Table {
    type Data = TableData;

    async fn resolve_at(self, path: String) -> Result<Option<TableData>> {
        Ok(Some(TableData {
            format: self.format,
            rows: self.rows.resolve(&path, "row").await?,
        }))
    }
}

impl From<Table> for Block {
    fn from(table: Table) -> Self {
        Self(Some(BlockKind::Table(table)))
    }
}

impl From<Table> for Child<Block> {
    fn from(table: Table) -> Self {
        Self::ready(table.into())
    }
}

#[derive(Default)]
pub struct Row {
    cells: Sequence<Cell>,
}

impl Row {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cell(mut self, cell: impl Into<Child<Cell>>) -> Self {
        self.cells.push(cell);
        self
    }

    pub fn cells(mut self, cells: impl Into<Sequence<Cell>>) -> Self {
        self.cells.append(cells);
        self
    }
}

impl Resolve for Row {
    type Data = Vec<CellData>;

    async fn resolve_at(self, path: String) -> Result<Option<Self::Data>> {
        Ok(Some(self.cells.resolve(&path, "cell").await?))
    }
}

#[derive(Default)]
pub struct Cell {
    format: CellFormat,
    blocks: Sequence<Block>,
}

impl Cell {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn format(mut self, format: CellFormat) -> Self {
        self.format = format;
        self
    }

    pub fn block(mut self, block: impl Into<Child<Block>>) -> Self {
        self.blocks.push(block);
        self
    }

    pub fn blocks(mut self, blocks: impl Into<Sequence<Block>>) -> Self {
        self.blocks.append(blocks);
        self
    }
}

impl Resolve for Cell {
    type Data = CellData;

    async fn resolve_at(self, path: String) -> Result<Option<CellData>> {
        Ok(Some(CellData {
            format: self.format,
            blocks: self.blocks.resolve(&path, "block").await?,
        }))
    }
}
