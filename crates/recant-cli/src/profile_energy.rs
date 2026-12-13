//! `recant profile --energy` (issue #262): the energy figure of a profile
//! ([`crate::profile`]) against CMOS, at each level, under a parameter
//! set. crates/recant-energy states the model, N_CMOS and the parameter
//! format; this file prints it, as a table and as JSON. Every figure is
//! labelled by its parameter set (`recant_energy::label`: CALIBRATED where
//! the gate is closed at the set's pick, else UNCALIBRATED; the set's name,
//! whether its model inputs come from our simulations, and the [I] inputs that carry it), with the tags that carry
//! it, and with the set's omitted costs; a level that stopped has no figure
//! (a part of a run is not a measurement). This is the one statement of
//! the JSON schema, `recant-energy/5` (2: `"measured"`, #266; 3: the set's
//! own calibration, `"set"`, `"gate"`, `"omitted"`, `"assumptions"` and the
//! figure's `"assumed"`, #23; 4: `"opt"`, #344; 5: the `io` class, #483):
//!
//! ```text
//! {
//!   "schema": "recant-energy/5",
//!   "calibration": CAL, "set": STRING,     the set's calibration line (word and name)
//!   "gate": "open" | "closed",             the gate's state the set states
//!   "omitted": STRING | null,              what no figure of the set includes
//!   "file": STRING, "lift": STRING | null,
//!   "opt": OPT | null,                     --lift with --opt (profile_json's OPT)
//!   "params": {
//!     "file": STRING,                      the set's file (--params, or the default set)
//!     "values": [VALUE, ...],              E_cell/E_CMOS, D/E_CMOS, eta (its lowest and highest point)
//!     "eta": [NUMBER, ...],                the η points
//!     "costs": [COST, ...],                one per class
//!     "assumptions": [ { "name": STRING, "source": STRING }, ... ]   the set's [I] composition inputs
//!   },
//!   "levels": { "rmir": LEVEL, "pisa": LEVEL }
//! }
//! VALUE = { "name": STRING, "low": NUMBER, "high": NUMBER, "tag": TAG, "source": STRING }
//! COST  = { "class": STRING, "scope": "data" | "step", "base": "rev" | "cmos",
//!           "low": NUMBER, "high": NUMBER, "tag": TAG, "source": STRING }
//! LEVEL = { "figure": FIGURE | null, "why_none": STRING | null }
//! FIGURE = {
//!   "calibration": CAL,
//!   "assumed": [ STRING, ... ],            carrying inputs tagged [I] (classes, `assume NAME`)
//!   "n_cmos": N, "n_cmos_from": "forward" | "given" | "measured",   --cmos-ops, --cmos-rv32
//!   "counts": { CLASS: N, ... },           every class (the names of profile::CLASSES)
//!   "by_eta": [ { "eta": NUMBER,
//!                 "ratio": RANGE,          E_sys/E_CMOS, every class
//!                 "multiplier": RANGE | null,
//!                 "data_only_ratio": RANGE,  the data classes alone (#142's form)
//!                 "data_only_multiplier": RANGE | null,
//!                 "by_class": { CLASS: RANGE, ... } }, ... ],
//!   "carried_by": [ { "name": STRING, "tag": TAG }, ... ],
//!   "sim_only": [ STRING, ... ]            carrying inputs whose only source is our simulation
//! }
//! CAL = "CALIBRATED" | "UNCALIBRATED"
//! RANGE = [LOW, HIGH]; a multiplier is null when its figure can be 0
//! TAG = "P" | "S" | "P-sim" | "I" | "SIM" | "SIM on I"
//! ```

use crate::args::EnergyOpts;
use crate::exit::Exit;
use crate::profile::{CLASSES, Class, Level, Profile};
use crate::stages::{self, fail};
use recant_energy::params::{D, E_CELL, ETA};
use recant_energy::{
    Base, CALIBRATED, DEFAULT, DEFAULT_PATH, Estimate, Params, Range, Reference, UNCALIBRATED,
    Value,
};
use recant_syntax::render::string;

/// The schema's name and version.
pub const SCHEMA: &str = "recant-energy/5";

const _: () = assert!(recant_mir::cost::WORD_BITS == recant_energy::WORD_BITS);

/// The gate's state `p` states, in words.
pub fn gate(p: &Params) -> &'static str {
    if p.calibration.gate_closed {
        "gate closed"
    } else {
        "gate open"
    }
}

/// The calibration word of `p` (CALIBRATED or UNCALIBRATED).
pub fn word(p: &Params) -> &'static str {
    if p.calibration.calibrated {
        CALIBRATED
    } else {
        UNCALIBRATED
    }
}

/// The parameter set of `e` and its file's name, read and checked against
/// the classes the profile counts before anything runs.
pub fn params(e: &EnergyOpts) -> Result<(Params, String), Exit> {
    let (text, name) = match &e.params {
        Some(f) => (stages::read(f)?, f.clone()),
        None => (DEFAULT.to_string(), DEFAULT_PATH.to_string()),
    };
    let p = checked(&text).map_err(|m| fail(Exit::Usage, format!("{name}: {m}")))?;
    Ok((p, name))
}

/// The parameter set `text`, parsed and checked against the classes the
/// profile counts.
pub fn checked(text: &str) -> Result<Params, String> {
    let p = recant_energy::parse(text)?;
    let names: Vec<&str> = CLASSES.iter().map(|(_, n)| *n).collect();
    recant_energy::priced(&p, &names)?;
    Ok(p)
}

/// The name of a class.
fn name(c: Class) -> &'static str {
    CLASSES
        .iter()
        .find(|(k, _)| *k == c)
        .map_or("?", |(_, n)| n)
}

/// A level's figures, or why it has none.
pub fn figure(l: &Level, p: &Params, e: &EnergyOpts) -> Result<Estimate, String> {
    if let Some(s) = l.stopped {
        return Err(format!(
            "the run stopped ({}): a part of a run is not a measurement",
            s.name()
        ));
    }
    let counts: Vec<(&str, u64)> = CLASSES.iter().map(|(c, n)| (*n, l.get(*c))).collect();
    recant_energy::estimate(p, &counts, name(Class::Forward), e.given())
}

/// The two levels, named as the profile table names them.
fn levels(p: &Profile) -> [(&'static str, &'static str, &Level); 2] {
    [("R-MIR", "rmir", &p.rmir), ("PISA-T", "pisa", &p.pisa)]
}

/// A range for people.
fn span(r: Range) -> String {
    format!("{:.3}-{:.3}", r.lo, r.hi)
}

/// A multiplier for people.
fn times(r: Option<Range>) -> String {
    r.map_or("-".to_string(), |r| format!("{:.2}-{:.2}", r.lo, r.hi))
}

/// A value's range for people.
fn ends(v: &Value) -> String {
    match v.lo == v.hi {
        true => v.lo.to_string(),
        false => format!("{}..{}", v.lo, v.hi),
    }
}

/// The model inputs with their names.
fn inputs(p: &Params) -> [(&'static str, &Value); 3] {
    [(E_CELL, &p.e_cell), (D, &p.d), (ETA, &p.eta.1)]
}

/// The figures of `p` as a table.
pub fn table(p: &Profile, ps: &Params, file: &str, e: &EnergyOpts) -> String {
    let what = crate::profile::heading(p);
    let mut o = format!(
        "energy of {what}: {} ({}; {}; every figure; #23, #24)\nmodel: crates/recant-energy/src/lib.rs (E_sys/E_CMOS over every class; data only: the data classes, #142's form; M = its inverse)\nparameters: {file}\n",
        word(ps),
        ps.calibration.name,
        gate(ps)
    );
    if let Some(om) = &ps.omitted {
        o += &format!("omitted from every figure: {om}\n");
    }
    for (n, v) in inputs(ps) {
        let r = match n {
            ETA => ps
                .eta
                .0
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(","),
            _ => ends(v),
        };
        o += &format!("  {n:<14} {r:<24} [{}]  {}\n", v.tag.name(), v.source);
    }
    for c in &ps.costs {
        let (scope, base) = (["step", "data"][usize::from(c.data)], base(c.base));
        let k = format!("{scope} {base} {}", ends(&c.k));
        o += &format!(
            "  class {:<9} {k:<18} [{}]  {}\n",
            c.class,
            c.k.tag.name(),
            c.k.source
        );
    }
    for (name, source) in &ps.assumptions {
        o += &format!("  assume {name:<16} [I]  {source}\n");
    }
    for (label, _, l) in levels(p) {
        if !l.output.is_empty() {
            o += &format!("{label} output: {:?}\n", l.output);
        }
        let f = match figure(l, ps, e) {
            Ok(f) => f,
            Err(why) => {
                o += &format!("{label}: no figure: {why}\n");
                continue;
            }
        };
        let from = match f.reference {
            Reference::Forward => {
                "the forward count: the CMOS program runs the same data operations and nothing else; not the CMOS count of lifted code"
            }
            Reference::Given => "given (--cmos-ops)",
            Reference::Measured => crate::profile_cmos::MEASURED,
        };
        o += &format!("{label}: N_CMOS = {} ({from})\n  counts:", f.n_cmos);
        let counts: Vec<String> = f.counts.iter().map(|(c, n)| format!("{c} {n}")).collect();
        o += &format!(" {}\n", counts.join(", "));
        o += &format!(
            "  {:<7}{:<16}{:<16}{:<16}{:<16}\n",
            "eta", "E_sys/E_CMOS", "M", "E (data only)", "M (data only)"
        );
        for a in &f.at {
            o += &format!(
                "  {:<7}{:<16}{:<16}{:<16}{:<16}{}\n",
                a.eta,
                span(a.ratio),
                times(a.ratio.inverse()),
                span(a.data_only),
                times(a.data_only.inverse()),
                word(ps),
            );
        }
        o += "  by class, the part of E_sys/E_CMOS at each eta:\n";
        for (k, (c, n)) in f.counts.iter().enumerate().filter(|(_, (_, n))| *n > 0) {
            let parts: Vec<String> = f.at.iter().map(|a| span(a.by_class[k])).collect();
            o += &format!("    {c:<10} {n:>8} steps  {}\n", parts.join("  "));
        }
        let carried: Vec<String> = f
            .carried_by
            .iter()
            .map(|c| format!("{} [{}]", c.name, c.tag.name()))
            .collect();
        o += &format!("  carried by: {}\n", carried.join(", "));
        o += &format!("  label: {}\n", recant_energy::label(ps, &f));
        if !f.sim_only.is_empty() {
            o += &format!("  [SIM]-only in: {}\n", f.sim_only.join(", "));
        }
    }
    o
}

/// A base's name in the file.
fn base(b: Base) -> &'static str {
    match b {
        Base::Rev => "rev",
        Base::Cmos => "cmos",
    }
}

/// A range as JSON.
fn pair(r: Range) -> String {
    format!("[{},{}]", r.lo, r.hi)
}

/// A multiplier as JSON.
fn pair_or_null(r: Option<Range>) -> String {
    r.map_or("null".to_string(), pair)
}

/// A list of JSON strings.
fn strings<'a>(xs: impl Iterator<Item = &'a str>) -> String {
    xs.map(string).collect::<Vec<_>>().join(",")
}

/// One figure of `p`'s set as JSON (the schema's FIGURE).
pub fn figure_json(f: &Estimate, p: &Params) -> String {
    let counts: Vec<String> = f
        .counts
        .iter()
        .map(|(c, n)| format!("{}:{n}", string(c)))
        .collect();
    let by_eta: Vec<String> = f
        .at
        .iter()
        .map(|a| {
            let parts: Vec<String> = f
                .counts
                .iter()
                .zip(&a.by_class)
                .map(|((c, _), r)| format!("{}:{}", string(c), pair(*r)))
                .collect();
            format!(
                "{{\"eta\":{},\"ratio\":{},\"multiplier\":{},\"data_only_ratio\":{},\"data_only_multiplier\":{},\"by_class\":{{{}}}}}",
                a.eta,
                pair(a.ratio),
                pair_or_null(a.ratio.inverse()),
                pair(a.data_only),
                pair_or_null(a.data_only.inverse()),
                parts.join(",")
            )
        })
        .collect();
    let carried: Vec<String> = f
        .carried_by
        .iter()
        .map(|c| {
            format!(
                "{{\"name\":{},\"tag\":{}}}",
                string(&c.name),
                string(c.tag.name())
            )
        })
        .collect();
    let from = match f.reference {
        Reference::Forward => "forward",
        Reference::Given => "given",
        Reference::Measured => "measured",
    };
    format!(
        "{{\"calibration\":{},\"assumed\":[{}],\"n_cmos\":{},\"n_cmos_from\":{},\"counts\":{{{}}},\"by_eta\":[{}],\"carried_by\":[{}],\"sim_only\":[{}]}}",
        string(word(p)),
        strings(recant_energy::assumed_inputs(f).into_iter()),
        f.n_cmos,
        string(from),
        counts.join(","),
        by_eta.join(","),
        carried.join(","),
        strings(f.sim_only.iter().map(String::as_str))
    )
}

/// The figures of `p` as one JSON object (the module doc's schema).
pub fn json(p: &Profile, ps: &Params, file: &str, e: &EnergyOpts) -> String {
    let value = |n: &str, v: &Value| {
        format!(
            "{{\"name\":{},\"low\":{},\"high\":{},\"tag\":{},\"source\":{}}}",
            string(n),
            v.lo,
            v.hi,
            string(v.tag.name()),
            string(&v.source)
        )
    };
    let values: Vec<String> = inputs(ps).iter().map(|(n, v)| value(n, v)).collect();
    let costs: Vec<String> = ps
        .costs
        .iter()
        .map(|c| {
            format!(
                "{{\"class\":{},\"scope\":{},\"base\":{},\"low\":{},\"high\":{},\"tag\":{},\"source\":{}}}",
                string(&c.class),
                string(["step", "data"][usize::from(c.data)]),
                string(base(c.base)),
                c.k.lo,
                c.k.hi,
                string(c.k.tag.name()),
                string(&c.k.source)
            )
        })
        .collect();
    let eta: Vec<String> = ps.eta.0.iter().map(f64::to_string).collect();
    let assumptions: Vec<String> = ps
        .assumptions
        .iter()
        .map(|(n, s)| format!("{{\"name\":{},\"source\":{}}}", string(n), string(s)))
        .collect();
    let lv: Vec<String> = levels(p)
        .iter()
        .map(|(_, key, l)| {
            let (fig, why) = match figure(l, ps, e) {
                Ok(f) => (figure_json(&f, ps), "null".to_string()),
                Err(w) => ("null".to_string(), string(&w)),
            };
            format!(
                "{}:{{\"figure\":{fig},\"why_none\":{why}{}}}",
                string(key),
                crate::profile_json::output_field(l)
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"calibration\":{},\"set\":{},\"gate\":{},\"omitted\":{},\"file\":{},\"lift\":{},\"opt\":{},\n\"params\":{{\"file\":{},\"values\":[{}],\"eta\":[{}],\"costs\":[{}],\"assumptions\":[{}]}},\n\"levels\":{{\n{}}}}}\n",
        string(SCHEMA),
        string(word(ps)),
        string(&ps.calibration.name),
        string(&gate(ps)[5..]),
        ps.omitted.as_deref().map_or("null".to_string(), string),
        string(&p.file),
        p.lift.as_deref().map_or("null".to_string(), string),
        crate::profile_opt::json(p.opt.as_ref()),
        string(file),
        values.join(","),
        eta.join(","),
        costs.join(","),
        assumptions.join(","),
        lv.join(",\n")
    )
}
