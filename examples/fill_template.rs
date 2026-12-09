//! Fill literal placeholders in a template's body and default headers and footers.
use cmi_docx_rs::{Docx, Error, Result};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [source, destination, pairs @ ..] = args.as_slice() else {
        return Err(usage());
    };
    if pairs.is_empty() || !pairs.len().is_multiple_of(2) {
        return Err(usage());
    }
    let mut doc = Docx::open(source)?;
    for pair in pairs.chunks_exact(2) {
        let matches = doc.replace_literal(&pair[0], &pair[1])?;
        eprintln!("{}: {matches} replacement(s)", pair[0]);
    }
    doc.save(destination)
}

fn usage() -> Error {
    Error::message(
        "usage: fill_template <source.docx> <destination.docx> <needle> <replacement> ...",
    )
}
