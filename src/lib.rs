#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod author;
pub mod edit;
mod error;
pub mod model;
mod package;
mod render;

pub use author::*;
pub use edit::Docx;
pub use error::{Error, Result};
pub use model::*;

impl Docx {
    /// Resolve a declaration, then insert it before an existing body paragraph.
    /// A skipped block or failed future leaves the original document untouched.
    pub async fn insert_block_before(
        &mut self,
        anchor: &edit::ParagraphHandle,
        block: impl Into<author::Block>,
        comment_author: Option<&str>,
    ) -> Result<()> {
        let resolved = block.into().resolve().await?;
        self.insert_before(anchor, resolved.as_slice(), comment_author)
    }

    /// Resolve a declaration, then insert it after an existing body paragraph.
    pub async fn insert_block_after(
        &mut self,
        anchor: &edit::ParagraphHandle,
        block: impl Into<author::Block>,
        comment_author: Option<&str>,
    ) -> Result<()> {
        let resolved = block.into().resolve().await?;
        self.insert_after(anchor, resolved.as_slice(), comment_author)
    }
}

impl Content {
    /// Compile a resolved declaration to an inspectable, editable document.
    pub fn to_docx(&self) -> Result<Docx> {
        Docx::from_package(render::render(self)?)
    }

    /// Serialize directly into an in-memory DOCX package.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        render::render(self)?.to_bytes()
    }

    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        let bytes = self.to_bytes()?;
        Ok(std::fs::write(path, bytes)?)
    }
}
