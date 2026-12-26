use crate::{apply_edits, format_edits, format_str};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

#[doc = "Format an inclusive, one-based range of original source lines in full file context."]
#[doc = "Lines beyond the end of the file have no effect."]
#[doc = ""]
#[doc = "# Errors"]
#[doc = "Returns diagnostics for a zero or reversed range, or for invalid source anywhere in the file."]
pub fn format_lines(
    source: &str,
    start_line: usize,
    end_line: usize,
) -> Result<String, Vec<Diagnostic>> {
    if start_line == 0 || start_line > end_line {
        return Err(vec![Diagnostic::new(
            Code::Syntax,
            Span::point(0),
            "expected 1 <= start_line <= end_line",
        )]);
    }
    let formatted = format_str(source)?;
    let mut edits = format_edits(source, &formatted);
    let boundary = crate::edits::line_ends(source)
        .nth(end_line - 1)
        .filter(|&end| end < source.len());
    edits.retain(|edit| {
        let joins_next_line = boundary == Some(edit.end_byte)
            && edit.start_byte < edit.end_byte
            && !edit.text.ends_with(['\n', '\r'])
            && !source[..edit.start_byte].ends_with(['\n', '\r'])
            && edit.start_byte > 0;
        edit.start_line <= end_line && edit.end_line >= start_line && !joins_next_line
    });
    Ok(apply_edits(source, &edits).expect("ordered edits from the same source"))
}
