//! Runs of lowered programs on core.bend's own `exec`, in Bend 2: the
//! real-tool oracle of the tests that check stated results (this crate's
//! tests/bend.rs) and of the R-MIR differential test (crates/recant-mir).
//!
//! [`source`] writes one Bend file: core.bend without its `main`, a
//! definition for each [`Exec`], and a `main` that returns every outcome.
//! [`bend`] runs it and [`outcomes`] reads the printed outcomes back.
//!
//! Like scripts/laws/check.sh, [`bend`] runs `bend` from PATH; where there is
//! none, it runs bun with the Bend checkout at [`BEND_CHECKOUT`] (check.sh
//! takes that path as `--bend PATH`; a test takes no options, and an
//! environment variable would need a fleet declaration, so the path is fixed
//! here).

use crate::runs::Outcome;
use std::path::Path;
use std::process::Command;

/// The Bend 2 checkout used when `bend` is not on PATH.
pub const BEND_CHECKOUT: &str = "/data/Dev/recant-spikes/bend/bend2/main.ts";

/// One run of core.bend's `exec`: the program `prog` (or its inverse) with
/// the table `procs` (core terms, as [`crate::lower::lower`] writes them).
#[derive(Clone, Debug)]
pub struct Exec {
    /// The procedure table, a `Procs` term.
    pub procs: String,
    /// The program, a `Stmt` term.
    pub prog: String,
    /// Run `inv(prog)` instead of `prog`.
    pub inverse: bool,
    /// Then run the inverse of what ran on its outcome (a second outcome).
    pub and_back: bool,
    /// The fuel.
    pub fuel: u32,
    /// The iteration budget.
    pub budget: u32,
    /// The start store: the `vars` variables, then the data memory (the
    /// run-line form, [`crate::runs::store`]).
    pub start: Vec<u32>,
    /// The number of variables.
    pub vars: usize,
}

impl Exec {
    /// How many outcomes the run gives: 1, or 2 with `and_back`.
    pub fn arity(&self) -> usize {
        1 + usize::from(self.and_back)
    }
}

/// A `Store` term: the first `vars` words are live variables, the rest the
/// data memory (`StNil{}` when there is none, as core.bend's examples
/// write a store without memory).
pub fn store(words: &[u32], vars: usize) -> String {
    let (vs, mem) = words.split_at(vars.min(words.len()));
    let end = match mem.is_empty() {
        true => String::from("StNil{}"),
        false => format!(
            "StMem{{{}MNil{{}}{}}}",
            mem.iter()
                .map(|v| format!("MCon{{lit({v}), "))
                .collect::<String>(),
            "}".repeat(mem.len())
        ),
    };
    let cons: String = vs.iter().map(|v| format!("StCon{{lit({v}), ")).collect();
    format!("{cons}{end}{}", "}".repeat(vs.len()))
}

/// A Bend file that runs every exec: `core` is the text of core.bend.
pub fn source(core: &str, execs: &[Exec]) -> String {
    // core.bend's own main is its last definition; the file brings its own
    let core = core.rfind("\ndef main(").map_or(core, |i| &core[..i]);
    let mut src = format!("{core}\n");
    let (mut tys, mut vals) = (Vec::new(), Vec::new());
    for (i, x) in execs.iter().enumerate() {
        let st = format!("ROk{{{}}}", store(&x.start, x.vars));
        let (f, b) = (x.fuel, x.budget);
        let (there, back) = match x.inverse {
            false => (format!("c{i}()"), format!("inv(c{i}())")),
            true => (format!("inv(c{i}())"), format!("c{i}()")),
        };
        let run = |c: &str, st: &str| format!("exec(ps{i}(), {f}n, {c}, {b}n, True{{}}, {st})");
        let fwd = run(&there, &st);
        let (ty, val) = match x.and_back {
            false => ("Outcome", fwd),
            true => (
                "Outcome & Outcome",
                format!("({fwd}, {})", run(&back, &fwd)),
            ),
        };
        src += &format!(
            "\ndef ps{i}() -> Procs:\n  {}\n\ndef c{i}() -> Stmt:\n  {}\n\n\
             def t{i}() -> {ty}:\n  {val}\n",
            x.procs, x.prog
        );
        tys.push(ty.to_string());
        vals.push(format!("t{i}()"));
    }
    let pair = |f: fn(&str, &str) -> String, xs: &[String]| {
        xs.iter()
            .rev()
            .cloned()
            .reduce(|acc, x| f(&x, &acc))
            .unwrap_or_default()
    };
    let ty = pair(|x, acc| format!("({x}) & ({acc})"), &tys);
    let val = pair(|x, acc| format!("({x}, {acc})"), &vals);
    src + &format!("\ndef main() -> {ty}:\n  {val}\n")
}

/// The outcomes in Bend's printed result, in order. A store's words come
/// out flat: its variables' words (a parked one's too: `StPark` keeps its
/// word), then its data memory's, so a store ends at `StNil` or at the
/// `MNil` of its memory.
pub fn outcomes(text: &str) -> Vec<Outcome> {
    flagged(text).into_iter().map(|(o, _)| o).collect()
}

/// The park flags of a store's variables, in order: `None` for a live
/// variable (`StCon`), `Some(z)` for one parked with mode `z` (`StPark`);
/// empty for a stop.
pub type Parks = Vec<Option<bool>>;

/// [`outcomes`], each with the park flags of its store.
pub fn flagged(text: &str) -> Vec<(Outcome, Parks)> {
    let (mut out, mut bits, mut words) = (Vec::new(), Vec::new(), Vec::new());
    let mut parks = Vec::new();
    // a parked cell's mode, the Bool before its word, is no bit of it
    let mut mode = false;
    for tok in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        match tok {
            "ROk" => {
                words.clear();
                parks.clear();
            }
            "StCon" => parks.push(None),
            "StPark" => mode = true,
            "True" | "False" if mode => {
                mode = false;
                parks.push(Some(tok == "True"));
            }
            "True" | "False" => bits.push(tok == "True"),
            "WNil" => {
                let w = bits
                    .iter()
                    .rev()
                    .fold(0u32, |acc, &b| (acc << 1) | u32::from(b));
                words.push(w);
                bits.clear();
            }
            "StNil" | "MNil" => out.push((
                Outcome::Ok(std::mem::take(&mut words)),
                std::mem::take(&mut parks),
            )),
            "SFuel" | "SAssert" | "SCheck" | "SMem" | "SParked" | "SNull" | "SHorizon" => {
                out.push((Outcome::Stop(tok.to_string()), Vec::new()))
            }
            _ => {}
        }
    }
    out
}

/// Run Bend 2 on `file` in `dir`; its standard output and error.
pub fn bend(dir: &Path, file: &str) -> std::io::Result<String> {
    let run = |cmd: &mut Command| cmd.current_dir(dir).output();
    let out = match run(Command::new("bend").arg(file)) {
        Ok(o) => o,
        Err(_) => run(Command::new("bun").arg(BEND_CHECKOUT).arg(file))?,
    };
    Ok(String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

/// Run every exec on core.bend (the text `core`) in a scratch directory
/// named after `tag` and the process, so two runs at a time do not share a
/// file: the outcomes of each exec ([`Exec::arity`] of them), or Bend's
/// output when it printed a different number of outcomes.
pub fn exec_all(core: &str, execs: &[Exec], tag: &str) -> Result<Vec<Vec<Outcome>>, String> {
    let all = exec_all_flagged(core, execs, tag)?;
    Ok(all
        .into_iter()
        .map(|x| x.into_iter().map(|(o, _)| o).collect())
        .collect())
}

/// [`exec_all`], each outcome with the park flags of its store.
pub fn exec_all_flagged(
    core: &str,
    execs: &[Exec],
    tag: &str,
) -> Result<Vec<Vec<(Outcome, Parks)>>, String> {
    let dir = std::env::temp_dir().join(format!("{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("scratch directory: {e}"))?;
    let text = std::fs::write(dir.join("run.bend"), source(core, execs))
        .and_then(|()| bend(&dir, "run.bend"));
    let _ = std::fs::remove_dir_all(&dir);
    let text = text.map_err(|e| format!("Bend 2: `bend` on PATH, or bun and the checkout: {e}"))?;
    let mut got = flagged(&text).into_iter();
    let want: usize = execs.iter().map(Exec::arity).sum();
    let mut out = Vec::new();
    for x in execs {
        let one: Vec<(Outcome, Parks)> = got.by_ref().take(x.arity()).collect();
        if one.len() < x.arity() {
            break;
        }
        out.push(one);
    }
    if out.len() != execs.len() || got.next().is_some() {
        let head = &text[..text.len().min(2000)];
        return Err(format!("Bend printed other than {want} outcomes:\n{head}"));
    }
    Ok(out)
}
