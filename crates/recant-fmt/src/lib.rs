#![doc = include_str!("../README.md")]

mod diff;
mod edits;
mod format;
mod json;
mod layout;
#[doc = "Bounded scoped worker pool for parallel file formatting."]
pub mod par;
mod range;
mod rewrite;

pub use edits::{TextEdit, apply_edits, format_edits};
pub use json::{JsonEntry, format_json, format_json_with_edits};
pub use range::format_lines;
use recant_ast::diag::Diagnostic;
use recant_syntax::parse::with_concrete;
use std::io;
use std::path::Path;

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

#[doc = "Return the unified line diff from `old` to `new` with three context lines."]
#[doc = ""]
#[doc = "Both sides carry `path` in the `--- a/` and `+++ b/` headers. Equal texts give an empty string."]
#[must_use]
pub fn unified_diff(path: &str, old: &str, new: &str) -> String {
    diff::unified(path, old, new)
}

#[doc = "Atomically replace the file at `path` with `formatted`."]
#[doc = ""]
#[doc = "The text goes to a temporary file beside the resolved target, takes the target's permissions and then renames over it. A symlink stays a symlink: its target gets the new text."]
#[doc = ""]
#[doc = "# Errors"]
#[doc = "Returns the I/O error if `path` does not resolve, or the temporary file cannot be written, take the permissions or be renamed. A target that is read-only or that the process cannot open for writing returns `PermissionDenied`: the target keeps its text and no temporary file is made. No temporary file stays after an error."]
pub fn replace_file(path: &Path, formatted: &str) -> io::Result<()> {
    rewrite::replace(path, formatted)
}
