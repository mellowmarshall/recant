#![doc = include_str!("../README.md")]

mod format;
mod layout;
mod syntax;

use recant_syntax::diag::Diagnostic;
use recant_syntax::parse::PARSE_STACK;
use std::thread;

#[doc = "Format Recant source with the Recant grammar and preserve its tokens and comments."]
#[doc = ""]
#[doc = "# Errors"]
#[doc = "Returns Recant diagnostics if the source has a lexical or grammar error."]
pub fn format_str(source: &str) -> Result<String, Vec<Diagnostic>> {
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .stack_size(PARSE_STACK)
            .spawn_scoped(
                scope,
                recant_meter::carry(|| {
                    let (tokens, tree) = syntax::parse(source)?;
                    let layout = layout::Layout::new(source, &tokens, &tree);
                    Ok(format::write(source, &tokens, &layout))
                }),
            )
            .map_err(|error| {
                vec![syntax::error(
                    0,
                    format!("cannot start the Recant parser: {error}"),
                )]
            })?;
        worker
            .join()
            .unwrap_or_else(|error| std::panic::resume_unwind(error))
    })
}
