#![doc = include_str!("../README.md")]

mod format;
mod layout;

use recant_syntax::diag::Diagnostic;
use recant_syntax::parse::with_concrete;

#[doc = "Format Recant source with the Recant grammar and preserve its tokens and comments."]
#[doc = ""]
#[doc = "# Errors"]
#[doc = "Returns Recant diagnostics if the source has a lexical or grammar error."]
pub fn format_str(source: &str) -> Result<String, Vec<Diagnostic>> {
    with_concrete(source, |tokens, tree| {
        let layout = layout::Layout::new(source, &tokens, &tree);
        format::write(source, &tokens, &layout)
    })
}
