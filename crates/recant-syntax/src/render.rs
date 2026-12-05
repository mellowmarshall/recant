//! The renderings of diagnostics: for people (`LINE:COLUMN: ID NAME:
//! MESSAGE`), as JSON, and the code table as Markdown
//! (spec/lang/DIAGNOSTICS.md). Lines and columns come from
//! [`Lines`]; nothing else computes them.

use recant_ast::diag::CODES;

use crate::laws::{laws_of, strings};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Lines;

/// The severity every diagnostic has.
pub const SEVERITY: &str = "error";

/// One diagnostic for people: `LINE:COLUMN: ID NAME: MESSAGE`.
pub fn human(d: &Diagnostic, lines: &Lines<'_>) -> String {
    let c = d.code;
    format!(
        "{}: {} {}: {}",
        lines.pos(d.span.start),
        c.id(),
        c.name(),
        d.message
    )
}

/// The diagnostics of `src` for people, one per line.
pub fn human_all(ds: &[Diagnostic], src: &str) -> String {
    let lines = Lines::new(src);
    ds.iter().map(|d| human(d, &lines) + "\n").collect()
}

/// One diagnostic as a JSON object, on one line:
/// `{"code", "name", "severity", "message", "span": {"start", "end"},
/// "line", "column", "expected", "hint", "laws"}`. `line` and `column` are
/// those of `span.start`; `expected` lists valid tokens or editions when available;
/// `hint` is the code's fix hint and `laws` the laws that list the code
/// (`crate::laws`).
pub fn json(d: &Diagnostic, lines: &Lines<'_>) -> String {
    let p = lines.pos(d.span.start);
    let expected: Vec<String> = d.expected.iter().map(|e| string(e)).collect();
    format!(
        "{{\"code\":{},\"name\":{},\"severity\":{},\"message\":{},\"span\":{{\"start\":{},\"end\":{}}},\"line\":{},\"column\":{},\"expected\":[{}],\"hint\":{},\"laws\":{}}}",
        string(&d.code.id()),
        string(d.code.name()),
        string(SEVERITY),
        string(&d.message),
        d.span.start,
        d.span.end,
        p.line,
        p.col,
        expected.join(","),
        string(d.code.hint()),
        strings(&laws_of(d.code))
    )
}

/// The diagnostics of `src` as a JSON array, one object per line.
pub fn json_all(ds: &[Diagnostic], src: &str) -> String {
    let lines = Lines::new(src);
    let items: Vec<String> = ds.iter().map(|d| json(d, &lines)).collect();
    match items.is_empty() {
        true => String::from("[]"),
        false => format!("[\n{}\n]", items.join(",\n")),
    }
}

/// `s` as a JSON string.
pub fn string(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if u32::from(c) < 0x20 => o.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// spec/lang/DIAGNOSTICS.md: the code table as Markdown.
pub fn codes_markdown() -> String {
    let mut o = String::from(
        "<!-- GENERATED from crates/recant-syntax/src/diag.rs by crates/recant-syntax (recant-codes); do not edit -->\n\
         # Recant diagnostic codes\n\n\
         The codes of the Recant v0 front end (`crates/recant-syntax`), from its one table \
         (`CODES` in `src/diag.rs`). The `charge` family is reported by the park-flag check on R-MIR \
         (`crates/recant-mir`, module `park`), which runs on every program the other checks accept. An identifier is `R-<family>-<number>` and is stable: \
         a new code takes the next number of its family, and a number is never reused. \
         Every diagnostic is an error, except two notes of the `energy` family (#390): `recant cost` reports \
         R-NRG-001 for each statement and R-NRG-002 for a procedure with no worst case; R-NRG-002 for an entry \
         point with a budget, and R-NRG-003, are errors, reported by `recant build` and `recant cost`. The reference (README.md, Diagnostics) describes \
         the renderings and the recovery.\n\n\
         The laws are those of spec/lang/laws.json (`crates/recant-syntax/src/laws.rs`) that list the code; \
         the hint says what to change so the diagnostic goes away, and the JSON rendering carries both.\n\n\
         | Code | Name | Family | Meaning | Core rule | Laws | Hint |\n\
         |---|---|---|---|---|---|---|\n",
    );
    for c in CODES {
        o += &format!(
            "| `{}` | `{}` | {} | {} | {} | {} | {} |\n",
            c.code.id(),
            c.name,
            c.kind.title(),
            c.meaning,
            c.rule,
            laws_of(c.code).join(", "),
            c.code.hint()
        );
    }
    o
}
