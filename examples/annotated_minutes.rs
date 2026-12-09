//! Write an annotated Word document. Pass an output path as the first argument.
use cmi_docx_rs::{Child, Document, Paragraph, Result, Run, Section};

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "minutes.docx".into());

    let status = Child::deferred(async { Ok("proposed".to_owned()) });
    let decision =
        Paragraph::new("Status: ").run(Run::new(status).comment("Confirm at the next meeting."));
    let minutes = Document::new()
        .title("Meeting minutes")
        .creator("Planning group")
        .comment_author("Reviewer")
        .section(
            Section::new()
                .block(Paragraph::heading(1, "Budget review"))
                .block(decision),
        );

    futures_executor::block_on(minutes.resolve())?.save(path)
}
