//! The two forms of a [`Profile`]: a table for people, and JSON
//! (`--json`). [`crate::profile`] defines every measure; this is the one
//! statement of the JSON schema, `recant-profile/5` (3: `"opt"`, #344;
//! 4: measured R-MIR `burn`/`park`/`memory` classes, removed stale `"burn_reason"`, #52;
//! 5: the `io` class, its steps no longer in `memory`, #483).
//! One object:
//!
//! ```text
//! {
//!   "schema": "recant-profile/5",
//!   "file": STRING,
//!   "lift": STRING | null,               the lifted function (--lift)
//!   "opt": OPT | null,                   --lift with --opt (crate::profile_opt::json)
//!   "levels": {
//!     "rmir": LEVEL,                      the R-MIR interpreter's run
//!     "pisa": LEVEL                       the emulator's run of the PISA-T program
//!   },
//!   "model_level": "rmir",                the level whose u #142's model uses (profile::MODEL_LEVEL)
//!   "ancillas": {
//!     "vars": N, "spilled_vars": N, "temp_slots": N,
//!     "registers": N,                     the most temporary registers named at once
//!     "store": N | null                   a lifted program's store ancillas
//!   }
//! }
//! LEVEL = {
//!   "outcome": STRING,                    as `recant run` prints it
//!   "finished": BOOL,                     the run reached its end (an unclean
//!                                         PISA-T end too: its outcome says
//!                                         "unclean", and the exit is 8)
//!   "stopped": STOPPED | null,            why it did not (profile::Stopped::name)
//!   "steps": N,                           the engine's own count
//!   "classes": CLASSES,                   every class, adding up to "steps"
//!   "ops": { OP: CLASSES, ... },          per operation (R-MIR kind, PISA-T mnemonic),
//!                                         in name order, only the classes it has
//!   "u": NUMBER | null,                   uncompute / forward; null when stopped
//!   "burn_fraction": NUMBER | null        null when stopped
//! }
//! OPT = { "proof": "proved" | "unproved" | "refused" | "unchanged",
//!         "rlimit": N | null, "why": STRING | null, "label": STRING }
//! STOPPED = "fuel" | "assert" | "check" | "limit" | "trap"
//! CLASSES = { "forward": N, "uncompute": N, "burn": N, "park": N,
//!             "memory": N, "control": N, "io": N }  (the names of profile::CLASSES)
//! ```

use crate::profile::{CLASS_COUNT, CLASSES, Class, Level, MODEL_LEVEL, Profile};
use recant_syntax::render::string;

/// The schema's name and version.
pub const SCHEMA: &str = "recant-profile/5";

/// The classes in `cs` as a JSON object; with `all`, the zero ones too.
fn classes(cs: &[u64; CLASS_COUNT], all: bool) -> String {
    let items: Vec<String> = CLASSES
        .iter()
        .zip(cs)
        .filter(|(_, n)| all || **n > 0)
        .map(|((_, name), n)| format!("{}:{n}", string(name)))
        .collect();
    format!("{{{}}}", items.join(","))
}

/// A number, or `null`.
fn num(x: Option<f64>) -> String {
    x.map_or("null".to_string(), |x| x.to_string())
}

pub(crate) fn output_field(l: &Level) -> String {
    if l.output.is_empty() {
        String::new()
    } else {
        format!(",\"output\":{:?}", l.output)
    }
}

fn level(l: &Level) -> String {
    let ops: Vec<String> = l
        .ops
        .iter()
        .map(|(op, cs)| format!("{}:{}", string(op), classes(cs, false)))
        .collect();
    format!(
        "{{\"outcome\":{},\"finished\":{},\"stopped\":{},\"steps\":{},\"classes\":{},\"ops\":{{{}}},\"u\":{},\"burn_fraction\":{}{}}}",
        string(&l.outcome),
        l.finished(),
        l.stopped.map_or("null".to_string(), |s| string(s.name())),
        l.steps,
        classes(&l.classes, true),
        ops.join(","),
        num(l.u()),
        num(l.burn_fraction()),
        output_field(l)
    )
}

/// The profile as one JSON object, on lines of its own.
pub fn json(p: &Profile) -> String {
    let a = &p.ancillas;
    format!(
        "{{\"schema\":{},\"file\":{},\"lift\":{},\"opt\":{},\n\"levels\":{{\n\"rmir\":{},\n\"pisa\":{}}},\n\"model_level\":{},\n\"ancillas\":{{\"vars\":{},\"spilled_vars\":{},\"temp_slots\":{},\"registers\":{},\"store\":{}}}}}\n",
        string(SCHEMA),
        string(&p.file),
        p.lift.as_deref().map_or("null".to_string(), string),
        crate::profile_opt::json(p.opt.as_ref()),
        level(&p.rmir),
        level(&p.pisa),
        string(MODEL_LEVEL),
        a.vars,
        a.spilled_vars,
        a.temp_slots,
        a.registers,
        a.store.map_or("null".to_string(), |n| n.to_string()),
    )
}

/// u for people: three decimals, `-` with no forward operation, or
/// `stop` when the run stopped.
fn u_text(l: &Level) -> String {
    match l.stopped {
        Some(_) => "stop".to_string(),
        None => l.u().map_or("-".to_string(), |u| format!("{u:.3}")),
    }
}

/// The profile as a table.
pub fn table(p: &Profile) -> String {
    let what = crate::profile::heading(p);
    let mut o = format!("profile of {what}\n{:<7}{:>9}", "level", "steps");
    for (_, name) in CLASSES {
        o += &format!("{name:>10}");
    }
    o += &format!("{:>8}{:>6}\n", "u", "burn");
    for (name, l) in [("R-MIR", &p.rmir), ("PISA-T", &p.pisa)] {
        o += &format!("{name:<7}{:>9}", l.steps);
        for n in l.classes {
            o += &format!("{n:>10}");
        }
        let burn = l.burn_fraction().map_or("stop".to_string(), |b| {
            if b == 0.0 {
                "0".to_string()
            } else {
                format!("{b:.3}")
            }
        });
        o += &format!("{:>8}{burn:>6}\n", u_text(l));
    }
    for (name, l) in [("R-MIR", &p.rmir), ("PISA-T", &p.pisa)] {
        o += &format!(
            "{name} outcome: {}{}",
            l.outcome,
            crate::stages::output_suffix(&l.output)
        );
        if let Some(s) = l.stopped {
            o += &format!(" (stopped: {}; a part of the run, so no u)", s.name());
        }
        o += &format!("\n{name} ops:");
        for (op, cs) in &l.ops {
            let parts: Vec<String> = CLASSES
                .iter()
                .zip(cs)
                .filter(|(_, n)| **n > 0)
                .map(|((_, c), n)| format!("{c} {n}"))
                .collect();
            o += &format!(" {op} ({});", parts.join(", "));
        }
        o += "\n";
    }
    o += &format!(
        "u for #142's model: the R-MIR u, {} (data operations only; src/profile.rs)\n",
        match p.rmir.stopped {
            Some(_) => "none: the run stopped".to_string(),
            None => u_text(&p.rmir),
        }
    );
    let (rb, pb) = (p.rmir.get(Class::Burn), p.pisa.get(Class::Burn));
    let burn_line = match (rb, pb) {
        (0, 0) => "0 steps (cleanly reversible)".to_string(),
        _ => format!("R-MIR {rb} steps, PISA-T {pb} steps"),
    };
    let a = &p.ancillas;
    o += &format!(
        "burn: {burn_line}\nlayout: {} variables, {} in the frame; {} temporary slots; the run named at most {} temporary registers at once",
        a.vars, a.spilled_vars, a.temp_slots, a.registers
    );
    if let Some(s) = a.store {
        o += &format!("; {s} store ancillas (lifted)");
    }
    o + "\n"
}
