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
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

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
    let mut out = String::with_capacity(words.len() * 24 + 13);
    for v in vs {
        let _ = write!(out, "StCon{{lit({v}), ");
    }
    if mem.is_empty() {
        out.push_str("StNil{}");
    } else {
        out.push_str("StMem{");
        for v in mem {
            let _ = write!(out, "MCon{{lit({v}), ");
        }
        out.push_str("MNil{}");
        for _ in 0..mem.len() {
            out.push('}');
        }
        out.push('}');
    }
    for _ in 0..vs.len() {
        out.push('}');
    }
    out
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
        let procs = split_term(&x.procs, &format!("ps{i}"), &mut src);
        let prog = split_term(&x.prog, &format!("c{i}"), &mut src);
        src += &format!(
            "\ndef ps{i}() -> Procs:\n  {procs}\n\ndef c{i}() -> Stmt:\n  {prog}\n\n\
             def t{i}() -> {ty}:\n  {val}\n",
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

fn scratch_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{tag}-{}-{seq}", std::process::id()))
}

fn parse_flagged(text: &str, execs: &[Exec]) -> Result<Vec<Vec<(Outcome, Parks)>>, String> {
    let mut got = flagged(text).into_iter();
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
        let head = &text[..text.floor_char_boundary(2000)];
        return Err(format!("Bend printed other than {want} outcomes:\n{head}"));
    }
    Ok(out)
}

/// [`exec_all`], each outcome with the park flags of its store.
pub fn exec_all_flagged(
    core: &str,
    execs: &[Exec],
    tag: &str,
) -> Result<Vec<Vec<(Outcome, Parks)>>, String> {
    let dir = scratch_dir(tag);
    std::fs::create_dir_all(&dir).map_err(|e| format!("scratch directory: {e}"))?;
    let text = std::fs::write(dir.join("run.bend"), source(core, execs))
        .and_then(|()| bend(&dir, "run.bend"));
    let _ = std::fs::remove_dir_all(&dir);
    let text = text.map_err(|e| format!("Bend 2: `bend` on PATH, or bun and the checkout: {e}"))?;
    parse_flagged(&text, execs)
}

/// The largest bracket depth of a term kept in one Bend definition (#534).
/// Bend 2 (bun 1.4.4, an 8 MiB stack) overflows its machine stack in its
/// checker at depth 4,094 and in its parser at depth 4,705, and a larger
/// stack limit does not move that; the lifted `gcd_euclid` (depth 6,262)
/// and `modexp16` (4,763) are past both. The deepest term below the limit
/// is `wrap_angle`'s (1,289), so no other program's file changes.
const MAX_TERM_DEPTH: usize = 1500;

/// One node of a core term: a constructor or function with its bracketed
/// arguments, or a bare word (a number or a name).
struct TermNode<'a> {
    /// The word before the bracket, or the bare word.
    head: &'a str,
    /// The bracket pair, when the node has arguments.
    delim: Option<(char, char)>,
    /// The arguments, as indexes of nodes.
    args: Vec<usize>,
}

/// The largest bracket depth of `term`, or `None` when its brackets do not
/// balance.
fn max_nesting_depth(term: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut max = 0usize;
    for b in term.bytes() {
        match b {
            b'{' | b'(' => {
                depth += 1;
                max = max.max(depth);
            }
            b'}' | b')' => {
                depth = depth.checked_sub(1)?;
            }
            _ => {}
        }
    }
    (depth == 0).then_some(max)
}

/// The core.bend type of a term whose head is `head` (the constructors of
/// `Procs`, `Stmt` and `Exp` in spec/core/core.bend, and its derived
/// `swap`), or `None`: only a term of a known type becomes a definition.
fn term_type(head: &str) -> Option<&'static str> {
    match head {
        "PNil" | "PCon" => Some("Procs"),
        "SSkip" | "SUpd" | "SSeq" | "SIf" | "SCall" | "SUncall" | "SLoop" | "SExch" | "SMxor"
        | "SPark" | "SWake" | "SBurn" | "SUnburn" | "swap" => Some("Stmt"),
        "ELit" | "EVar" | "EAdd" | "ESub" | "EXor" | "EAnd" | "EOr" | "ENot" | "EEq" | "ELt"
        | "EMul" | "EShlw" | "EShrw" | "ESarw" | "EShl" | "EShr" => Some("Exp"),
        _ => None,
    }
}

/// `term` with each subterm whose height reaches [`MAX_TERM_DEPTH`] written
/// as its own definition `{prefix}_{k}` (appended to `defs`) and named there
/// by a call `{prefix}_{k}()`: the same value, with no definition deeper
/// than the limit. A term within the limit is returned as it is, and so is
/// a term this reader does not read whole (words, `,` and balanced `{}` and
/// `()` only): Bend then reports its own limit, as before #534. No
/// recursion: the term's depth is what overflowed Bend's stack.
fn split_term(term: &str, prefix: &str, defs: &mut String) -> String {
    if max_nesting_depth(term).is_none_or(|d| d <= MAX_TERM_DEPTH) {
        return term.to_string();
    }
    let bytes = term.as_bytes();
    let mut nodes: Vec<TermNode<'_>> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut post: Vec<usize> = Vec::new();
    let mut root: Option<usize> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let b = bytes[i];
        if b == b',' {
            i += 1;
        } else if b == b'}' || b == b')' {
            let Some(idx) = stack.pop() else {
                return term.to_string();
            };
            let want = if b == b'}' { ('{', '}') } else { ('(', ')') };
            if nodes[idx].delim != Some(want) {
                return term.to_string();
            }
            i += 1;
            post.push(idx);
            if let Some(&parent) = stack.last() {
                nodes[parent].args.push(idx);
            } else if root.replace(idx).is_some() {
                return term.to_string();
            }
        } else if b.is_ascii_alphanumeric() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let head = &term[start..i];
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let idx = nodes.len();
            if i < bytes.len() && (bytes[i] == b'{' || bytes[i] == b'(') {
                let delim = if bytes[i] == b'{' {
                    ('{', '}')
                } else {
                    ('(', ')')
                };
                i += 1;
                nodes.push(TermNode {
                    head,
                    delim: Some(delim),
                    args: Vec::new(),
                });
                stack.push(idx);
            } else {
                nodes.push(TermNode {
                    head,
                    delim: None,
                    args: Vec::new(),
                });
                post.push(idx);
                if let Some(&parent) = stack.last() {
                    nodes[parent].args.push(idx);
                } else if root.replace(idx).is_some() {
                    return term.to_string();
                }
            }
        } else {
            return term.to_string();
        }
    }
    let Some(root) = root else {
        return term.to_string();
    };
    if !stack.is_empty() {
        return term.to_string();
    }

    let mut rendered = vec![(String::new(), 0usize); nodes.len()];
    let mut count = 0usize;
    for &idx in &post {
        let Some((open, close)) = nodes[idx].delim else {
            rendered[idx] = (nodes[idx].head.to_string(), 0);
            continue;
        };
        let mut max_child = 0usize;
        let mut cap = nodes[idx].head.len() + 2;
        for (k, &c) in nodes[idx].args.iter().enumerate() {
            if k > 0 {
                cap += 2;
            }
            cap += rendered[c].0.len();
            max_child = max_child.max(rendered[c].1);
        }
        let h = 1 + max_child;
        let mut text = String::with_capacity(cap);
        text.push_str(nodes[idx].head);
        text.push(open);
        for (k, &c) in nodes[idx].args.iter().enumerate() {
            if k > 0 {
                text.push_str(", ");
            }
            text.push_str(&std::mem::take(&mut rendered[c].0));
        }
        text.push(close);
        if idx != root
            && h >= MAX_TERM_DEPTH
            && let Some(ty) = term_type(nodes[idx].head)
        {
            let name = format!("{prefix}_{count}");
            count += 1;
            defs.push_str(&format!("\ndef {name}() -> {ty}:\n  {text}\n"));
            rendered[idx] = (format!("{name}()"), 1);
            continue;
        }
        rendered[idx] = (text, h);
    }
    std::mem::take(&mut rendered[root].0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn store_streaming_matches_expected_terms() {
        assert_eq!(store(&[], 0), "StNil{}");
        assert_eq!(store(&[1, 2], 5), "StCon{lit(1), StCon{lit(2), StNil{}}}");
        assert_eq!(store(&[99], 0), "StMem{MCon{lit(99), MNil{}}}");
        assert_eq!(
            store(&[1, 2, 10, 20], 2),
            "StCon{lit(1), StCon{lit(2), StMem{MCon{lit(10), MCon{lit(20), MNil{}}}}}}"
        );
        assert_eq!(
            store(&[u32::MAX, 0], 1),
            "StCon{lit(4294967295), StMem{MCon{lit(0), MNil{}}}}"
        );
    }

    #[test]
    fn scratch_dir_returns_distinct_monotonic_paths() {
        let tmp = std::env::temp_dir();
        let prefix = format!("ast-bug1-{}-", std::process::id());
        let dirs: Vec<PathBuf> = (0..16).map(|_| scratch_dir("ast-bug1")).collect();
        let unique: HashSet<&PathBuf> = dirs.iter().collect();
        assert_eq!(unique.len(), 16);
        let seqs: Vec<u64> = dirs
            .iter()
            .map(|p| {
                assert_eq!(p.parent(), Some(tmp.as_path()));
                let name = p.file_name().unwrap().to_str().unwrap();
                name.strip_prefix(&prefix).unwrap().parse().unwrap()
            })
            .collect();
        assert!(seqs.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn parse_flagged_truncates_multibyte_utf8_at_char_boundary() {
        let execs = [Exec {
            procs: String::from("PNil{}"),
            prog: String::from("SSkip{}"),
            inverse: false,
            and_back: false,
            fuel: 1,
            budget: 0,
            start: Vec::new(),
            vars: 0,
        }];
        let hdr = "Bend printed other than 1 outcomes:\n";
        for (pad, ch, on_boundary, tail) in [
            (1999, '€', false, ""),
            (1998, '😀', false, ""),
            (1997, '€', true, "€"),
        ] {
            let mut text = "a".repeat(pad);
            text.push(ch);
            text.push_str("tail");
            assert_eq!(text.is_char_boundary(2000), on_boundary);
            let err = parse_flagged(&text, &execs).unwrap_err();
            assert_eq!(err, format!("{hdr}{}{tail}", "a".repeat(pad)));
        }
        let err = parse_flagged("bad", &execs).unwrap_err();
        assert_eq!(err, format!("{hdr}bad"));
    }
}
