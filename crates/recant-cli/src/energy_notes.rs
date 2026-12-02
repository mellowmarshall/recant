//! The energy family's diagnostics (`R-NRG`, spec/lang/DIAGNOSTICS.md;
//! #390): one statement's worst-case events (R-NRG-001, a note), a
//! procedure with no worst case (R-NRG-002, a note, or an error for an
//! entry point with a budget) and an entry point over its budget
//! (R-NRG-003, an error, [`crate::energy_budget`]). Each is for people
//! (`PROGRAM:PLACE: ID NAME: MESSAGE`) or one JSON object:
//!
//! ```text
//! {"code", "name", "severity": "note" | "error", "program", "procedure",
//!  "line": N | null, "site", "text", "message",
//!  "events": {"data", "erased_bits", "fanouts", "parks", "memory", "control"} | null}
//! ```
//!
//! `line` and `text` are the source line and its text (null and "" for a
//! lifted program); `site` is the R-MIR place (`block B statement K`, or
//! `block B end`); `events` are the statement's (R-NRG-001) or the
//! procedure's worst case (R-NRG-003).

use crate::energy_programs::Costed;
use recant_mir::cost::{CLASSES, Events, ProcId, statements};
use recant_mir::interp::Site;
use recant_syntax::diag::Code;
use recant_syntax::render::string;
use recant_syntax::span::Span;

/// One diagnostic of the family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The code.
    pub code: Code,
    /// An error, not a note.
    pub error: bool,
    /// The program's id.
    pub program: String,
    /// The procedure's name.
    pub proc: String,
    /// The source line.
    pub line: Option<u32>,
    /// The R-MIR place.
    pub site: String,
    /// The source line's text.
    pub text: String,
    /// The explanation.
    pub message: String,
    /// The events it is about.
    pub events: Option<Events>,
    /// The statement's source span, for a native program (not in the
    /// JSON object: `line` and `text` say where it is).
    pub span: Option<Span>,
}

/// The R-MIR place of `site`.
pub fn site(s: Site) -> String {
    match s {
        Site::Instr(b, k) => format!("block {b} statement {k}"),
        Site::Head(b) => format!("block {b} start"),
        Site::Tail(b) => format!("block {b} end"),
    }
}

/// The events as `class=n` words.
pub fn words(e: &Events) -> String {
    let w: Vec<String> = CLASSES
        .iter()
        .zip(e.0)
        .map(|(c, n)| format!("{c}={n}"))
        .collect();
    w.join(" ")
}

impl Note {
    /// A note of `code` at `at` of procedure `p` of `c`.
    pub fn at(c: &Costed, p: ProcId, at: Site, code: Code, message: String) -> Note {
        let line = c.line(p, at);
        Note {
            code,
            error: false,
            program: c.id.clone(),
            proc: recant_mir::cost::proc(&c.module, p).name.clone(),
            line,
            site: site(at),
            text: line.map_or(String::new(), |n| c.text(n).to_string()),
            message,
            events: None,
            span: (c.source.as_ref()).and_then(|(_, m)| m.at(p, at).map(|s| s.span)),
        }
    }

    /// For people: `PROGRAM:LINE: ID NAME: MESSAGE` (the R-MIR place for
    /// a program with no source).
    pub fn human(&self) -> String {
        let place = self
            .line
            .map_or(format!("{} {}", self.proc, self.site), |n| n.to_string());
        format!(
            "{}:{place}: {} {}: {}",
            self.program,
            self.code.id(),
            self.code.name(),
            self.message
        )
    }

    /// As one JSON object (module doc).
    pub fn json(&self) -> String {
        let events = self.events.map_or("null".to_string(), |e| {
            let kv: Vec<String> = CLASSES
                .iter()
                .zip(e.0)
                .map(|(c, n)| format!("{}:{n}", string(c)))
                .collect();
            format!("{{{}}}", kv.join(","))
        });
        format!(
            "{{\"code\":{},\"name\":{},\"severity\":{},\"program\":{},\"procedure\":{},\"line\":{},\"site\":{},\"text\":{},\"message\":{},\"events\":{events}}}",
            string(&self.code.id()),
            string(self.code.name()),
            string(if self.error { "error" } else { "note" }),
            string(&self.program),
            string(&self.proc),
            self.line.map_or("null".to_string(), |n| n.to_string()),
            string(&self.site),
            string(&self.text),
            string(&self.message),
        )
    }
}

/// The blame of every procedure of `c`: an R-NRG-001 note per statement
/// and block end with its events, and an R-NRG-002 note per procedure with
/// no worst case, at its reason's place.
pub fn blame(c: &Costed) -> Vec<Note> {
    let mut out = Vec::new();
    for (p, name) in c.procs() {
        if let Err(u) = c.costs.of(p) {
            let msg = format!("`{name}` has no worst case: {}", u.reason(&c.module));
            out.push(Note::at(c, p, u.site(), Code::Unbounded, msg));
            continue;
        }
        for (s, e) in statements(&c.module, &c.costs, p) {
            let Ok(e) = e else { continue };
            let mut n = Note::at(c, p, s, Code::StatementEvents, words(&e));
            n.events = Some(e);
            out.push(n);
        }
    }
    out
}
