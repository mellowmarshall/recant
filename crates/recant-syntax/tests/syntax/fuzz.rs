//! Truncated and mutated examples, made by a fixed pseudo-random sequence
//! (so every run reads the same programs): the front end never panics,
//! ends, and reports between 1 and `MAX_DIAGNOSTICS` diagnostics, each with
//! a span of the source that renders in both forms; a mutant that is
//! accepted prints back to the same tree.

use crate::json;

use recant_ast::diag::MAX_DIAGNOSTICS;
use recant_syntax::render::human_all;
use recant_syntax::{parse, parse_checked, print::print};
use std::path::PathBuf;

fn examples() -> Vec<String> {
    // spec/lang/examples and its memory/ (#315)
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples");
    let mut out: Vec<(PathBuf, String)> = [dir.clone(), dir.join("memory")]
        .iter()
        .flat_map(|d| std::fs::read_dir(d).expect("spec/lang/examples exists"))
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| {
            let src = std::fs::read_to_string(&p).expect("example is readable");
            (p, src)
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, s)| s).collect()
}

/// `src` with every comment cut (a comment is `//` to the end of its line,
/// spec/lang/README.md, Layout; there are no block comments and no
/// strings) and the lines left empty dropped: the code the mutants should
/// break. A mutation inside a comment almost always leaves a program that
/// still parses, and the mutants' positions depend on the source's length,
/// so keeping comments, or the empty lines they leave, would tie the
/// accepted share to the examples' doc text (#352).
fn code_of(src: &str) -> String {
    src.lines()
        .map(|l| l.find("//").map_or(l, |at| &l[..at]).trim_end())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cutting the comments keeps each example's program: the same tree.
#[test]
fn code_of_keeps_every_example() {
    for src in examples() {
        let code = code_of(&src);
        let tree = |s: &str| {
            parse(s)
                .unwrap_or_else(|d| panic!("{s:?}: {d:?}"))
                .unspanned()
        };
        assert_eq!(tree(&code), tree(&src), "{code:?}");
        assert!(!code.contains("//"), "{code:?}");
    }
}

/// A linear congruential generator (Knuth's MMIX constants).
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap_or_default() % n.max(1)
    }
}

/// Text a mutation inserts: symbols, keywords, bad characters, line ends.
const PIECES: &[&str] = &[
    ";",
    "(",
    ")",
    "=",
    "==",
    "+=",
    "<=>",
    "!",
    "@",
    "\"",
    "\\",
    "é",
    "\r",
    "\n",
    "\t",
    " fi ",
    " if ",
    " then ",
    " else ",
    " from ",
    " do ",
    " loop ",
    " until ",
    " procedure ",
    " call ",
    " skip ",
    "0x",
    "99999999999",
    "//",
    " x0 ",
];

fn mutate(src: &str, rng: &mut Lcg) -> String {
    let mut c: Vec<char> = src.chars().collect();
    for _ in 0..=rng.below(3) {
        let at = rng.below(c.len() + 1);
        match rng.below(4) {
            0 => {
                let end = (at + 1 + rng.below(12)).min(c.len());
                c.drain(at.min(end)..end);
            }
            1 => {
                let piece = PIECES[rng.below(PIECES.len())];
                c.splice(at..at, piece.chars());
            }
            2 => {
                let end = (at + 1 + rng.below(30)).min(c.len());
                let copy: Vec<char> = c[at.min(end)..end].to_vec();
                let to = rng.below(c.len() + 1);
                c.splice(to..to, copy);
            }
            _ => {
                let other = rng.below(c.len().max(1));
                if at < c.len() && other < c.len() {
                    c.swap(at, other);
                }
            }
        }
    }
    c.into_iter().collect()
}

/// Read `src`; on a rejection check every diagnostic, on an acceptance
/// the round trip. Whether it was accepted.
fn read(src: &str) -> bool {
    match parse_checked(src) {
        Ok(p) => {
            let again = parse(&print(&p)).unwrap_or_else(|d| panic!("{src:?}: {d:?}"));
            assert_eq!(again.unspanned(), p.unspanned(), "{src:?}");
            true
        }
        Err(ds) => {
            assert!(
                !ds.is_empty() && ds.len() <= MAX_DIAGNOSTICS,
                "{src:?}: {ds:?}"
            );
            for d in &ds {
                let s = d.span;
                assert!(s.start <= s.end && s.end <= src.len(), "{src:?}: {d}");
                assert!(src.is_char_boundary(s.start) && src.is_char_boundary(s.end));
            }
            json::assert_json(&ds, src);
            assert_eq!(human_all(&ds, src).lines().count(), ds.len());
            false
        }
    }
}

#[test]
fn truncated_examples_smoke() {
    for src in examples().into_iter().take(5) {
        for end in src.char_indices().map(|(b, _)| b).step_by(64) {
            read(&src[..end]);
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: full corpus truncation fuzz"]
fn truncated_examples() {
    for src in examples() {
        let ends: Vec<usize> = src.char_indices().map(|(b, _)| b).step_by(3).collect();
        for end in ends {
            read(&src[..end]);
        }
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_mutated_examples() {
    let _budget = recant_meter_budgets::budget!();
    let mut rng = Lcg(119);
    let (mut accepted, mut total) = (0, 0);
    for src in examples().iter().map(|s| code_of(s)) {
        for _ in 0..300 {
            accepted += usize::from(read(&mutate(&src, &mut rng)));
            total += 1;
        }
    }
    eprintln!("{accepted} of {total} mutants of the examples' code are accepted");
    // the mutants are mostly broken, but not all: 308 of 7200 parse
    // (2026-11-08, #352); comments in the examples, and blank lines, do
    // not move the count
    assert!(
        accepted > 0 && accepted < total / 2,
        "{accepted} of {total}"
    );
}

/// Several examples one after another, with every line end removed: one
/// long line of many errors.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: full corpus truncation fuzz"]
fn many_errors_on_one_line() {
    let all: String = examples().concat().replace(['\n', '\r'], " ");
    read(&all);
    read(&all.replace(';', ""));
    read(&all.replace(' ', "@"));
}
