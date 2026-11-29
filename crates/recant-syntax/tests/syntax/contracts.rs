//! Procedure contracts (#33 slice 1, issue #916; spec/lang/README.md,
//! Contracts) on the real examples that carry them.
//!
//! - Every new code (`R-WF-021` to `R-WF-024`), and the older codes a
//!   clause can give, from one mistake in a real contract or body.
//! - Erasure: each annotated example is the same tree, and lowers to the
//!   same core terms, as its source with the clauses cut out.
//! - The clauses read on the examples' stated runs (their run lines, and
//!   the RFC 8439 section 2.1.1 vector for the quarter round) hold, and fail
//!   on a run whose result is one bit off.
//! - The subject of a template names its parameter words apart from the
//!   program's words, and slice 1 refuses a template with array parameters.

use crate::cases::{At, example, expect, want};
use recant_syntax::contracts::{self, Contracted, Side, Words};
use recant_syntax::diag::Code;
use recant_syntax::lower::lower;
use recant_syntax::runs::{Outcome, runs};
use recant_syntax::{parse, parse_checked};

const POPCOUNT: &str = "scoped/popcount.rc";
const FIR: &str = "scoped/fir.rc";
const CHACHA: &str = "scoped/chacha_qr_proc.rc";
const PID: &str = "scoped/pid_struct.rc";

/// The examples that carry contracts: (file, procedure, requires clauses,
/// ensures clauses).
const ANNOTATED: [(&str, &str, usize, usize); 4] = [
    (POPCOUNT, "main", 0, 4),
    (FIR, "main", 0, 1),
    (CHACHA, "qr", 0, 4),
    (PID, "pid_step", 3, 5),
];

fn contracted(name: &str) -> Contracted {
    contracts::parse(&example(name)).unwrap_or_else(|d| panic!("{name}: {d:?}"))
}

/// `src` with its contract clauses cut out (a clause and the lines that
/// continue it, indented past the body's two spaces).
fn erased(src: &str) -> String {
    let mut out = String::new();
    let mut clause = false;
    for line in src.lines() {
        let t = line.trim_start();
        clause = t.starts_with("requires")
            || t.starts_with("ensures")
            || (clause && line.starts_with("   "));
        if !clause {
            out += line;
            out.push('\n');
        }
    }
    out
}

#[test]
fn clauses_are_read_then_erased() {
    for (name, proc, req, ens) in ANNOTATED {
        let src = example(name);
        let c = contracted(name);
        let [k] = &c.contracts[..] else {
            panic!("{name}: one contract, got {}", c.contracts.len());
        };
        assert_eq!(k.proc.text, proc, "{name}");
        let count = |s: Side| k.clauses.iter().filter(|c| c.side == s).count();
        assert_eq!(
            (count(Side::Requires), count(Side::Ensures)),
            (req, ens),
            "{name}"
        );
        let cut = erased(&src);
        assert_ne!(cut, src, "{name}: the clauses are cut");
        let plain = parse_checked(&cut).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        let read = parse(&src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        assert_eq!(read.unspanned(), plain.unspanned(), "{name}: the tree");
        assert_eq!(c.program.unspanned(), plain.unspanned(), "{name}: the tree");
        assert_eq!(lower(&read), lower(&plain), "{name}: the core terms");
    }
}

/// Every clause of `name`'s contract holds on each stated run that ends
/// (`main`'s contract), and some clause fails when the result's word
/// `flip` is one bit off.
fn holds_on_runs(name: &str, flip: usize) {
    let src = example(name);
    let c = contracted(name);
    let sub = c.subject(&c.contracts[0]).expect("a subject");
    let names = &c.program.vars;
    let n = names.len();
    let mut checked = 0;
    for r in runs(&src).expect("run lines") {
        let Outcome::Ok(end) = &r.want else { continue };
        let entry = Words {
            names,
            words: &r.start[..n],
            mem: &r.start[n..],
        };
        let all = |end: &[u32]| {
            let exit = Words {
                names,
                words: &end[..n],
                mem: &end[n..],
            };
            sub.clauses
                .iter()
                .all(|k| k.holds(&entry, &exit) == Some(true))
        };
        assert!(all(end), "{name}: {r:?}");
        let mut off = end.clone();
        off[flip] ^= 1;
        assert!(!all(&off), "{name}: word {flip} one bit off: {off:?}");
        checked += 1;
    }
    assert!(checked >= 2, "{name}: the runs that end");
}

#[test]
fn stated_runs_meet_main_contracts() {
    holds_on_runs(POPCOUNT, 1);
    holds_on_runs(FIR, 0);
}

/// The quarter round's contract on the RFC 8439 section 2.1.1 vector (the
/// first run line's second tuple), on its template's parameter words.
#[test]
fn rfc_vector_meets_the_quarter_round_contract() {
    let c = contracted(CHACHA);
    let sub = c.subject(&c.contracts[0]).expect("a subject");
    let names = &sub.program.vars;
    let words: Vec<&str> = names.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(
        words,
        [
            "a0", "b0", "c0", "d0", "a1", "b1", "c1", "d1", "out", "a", "b", "c", "d"
        ]
    );
    let state = |abcd: [u32; 4]| [[0; 9].as_slice(), &abcd].concat();
    let start = state([0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567]);
    let end = state([0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb]);
    let entry = Words {
        names,
        words: &start,
        mem: &[],
    };
    let holds = |end: &[u32]| {
        let exit = Words {
            names,
            words: end,
            mem: &[],
        };
        sub.clauses
            .iter()
            .map(|k| k.holds(&entry, &exit))
            .collect::<Vec<_>>()
    };
    assert_eq!(holds(&end), [Some(true); 4]);
    for w in 9..13 {
        let mut off = end.clone();
        off[w] ^= 1 << 31;
        assert!(holds(&off).contains(&Some(false)), "word {w} off");
    }
}

#[test]
fn a_template_subject_names_its_parameter_words_apart() {
    let c = contracted(PID);
    let sub = c.subject(&c.contracts[0]).expect("a subject");
    let names: Vec<&str> = sub.program.vars.iter().map(|n| n.text.as_str()).collect();
    let n = c.program.vars.len();
    // `y` is main's slot, so the parameter `y` takes `y_1`
    assert_eq!(
        names[n..],
        [
            "gains__kp",
            "gains__ki",
            "gains__kd",
            "s__integ",
            "s__prev",
            "sp",
            "y_1",
            "u_out",
            "old_prev",
            "integ_excess"
        ]
    );
    // the slots err, dy, acc, i, y, r, u, old_p, excess, _arr are zero at
    // entry
    assert_eq!(sub.zero, (5..15).collect::<Vec<_>>());
    lower(&sub.program).unwrap_or_else(|d| panic!("{d:?}"));
}

#[test]
fn slice_one_proves_no_template_with_an_array_parameter() {
    let src = example("scoped/array_mix_proc.rc").replacen(
        "procedure mix(array dst[4], array src[4], key)\n",
        "procedure mix(array dst[4], array src[4], key)\n  ensures key == old(key)\n",
        1,
    );
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let why = c.subject(&c.contracts[0]).expect_err("refused");
    assert!(why.contains("array parameter `dst`"), "{why}");
}

#[test]
fn a_local_of_the_body_is_out_of_contract_scope() {
    expect(
        PID,
        &[("requires u_out == 0", "requires err == 0")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 12),
            "err",
            "only the procedure's interface",
        )],
    );
}

#[test]
fn an_undeclared_word_is_out_of_contract_scope() {
    expect(
        CHACHA,
        &[("old(a) + old(b)", "old(a) + old(e)")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 56),
            "e",
            "neither a parameter",
        )],
    );
}

#[test]
fn an_assignment_is_a_contract_effect() {
    expect(
        PID,
        &[("requires u_out == 0", "requires u_out = 0")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 12),
            "u_out = 0",
            "write `x == e`",
        )],
    );
}

#[test]
fn an_update_is_a_contract_effect() {
    expect(
        CHACHA,
        &[("c - d == old(c) + ((d >> 8 | d << 24) ^ a)", "c -= d")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 11),
            "c -= d",
            "never run",
        )],
    );
}

#[test]
fn a_swap_is_a_contract_effect() {
    expect(
        POPCOUNT,
        &[("ensures x == old(x)", "ensures x <=> c")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 11),
            "x <=> c",
            "a swap would write",
        )],
    );
}

#[test]
fn old_in_a_requires_clause_is_misplaced() {
    expect(
        PID,
        &[("requires old_prev == 0", "requires old_prev == old(s.prev)")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 24),
            "old(s.prev)",
            "entry state already",
        )],
    );
}

#[test]
fn old_of_a_const_is_misplaced() {
    expect(
        PID,
        &[("!(s.integ >$ INTEG_MAX)", "!(s.integ >$ old(INTEG_MAX))")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 24),
            "old(INTEG_MAX)",
            "no entry state",
        )],
    );
}

#[test]
fn old_in_a_statement_is_misplaced() {
    expect(
        CHACHA,
        &[(
            "a += b; d ^= a; d rotl= 16;",
            "a += old(b); d ^= a; d rotl= 16;",
        )],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 8),
            "old(b)",
            "`old` in a statement",
        )],
    );
}

#[test]
fn a_memory_read_in_a_statement_is_refused() {
    expect(
        FIR,
        &[("y += t * (i + 1);", "y += m[i] * (i + 1);")],
        &[want(
            Code::MemoryRead,
            At::Edit(0, 0, 12),
            "m[i]",
            "not a value in a statement",
        )],
    );
}

#[test]
fn raw_memory_in_a_contract_of_a_program_with_arrays_is_refused() {
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == m[0]")],
        &[want(
            Code::RawMemoryMix,
            At::Edit(0, 0, 21),
            "m[0]",
            "declared arrays own",
        )],
    );
}

/// A parameterized procedure's contract cannot read a declared word: a
/// call could pass it as an argument (L2 checks the body only).
#[test]
fn a_declared_word_is_out_of_a_parameterized_contract() {
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == setpoint")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "setpoint",
            "a call may pass it",
        )],
    );
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == st.prev")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "st",
            "or a struct that holds it",
        )],
    );
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == meas")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "meas",
            "a call may pass it",
        )],
    );
}

#[test]
fn an_array_in_a_contract_is_not_a_word() {
    expect(
        "scoped/array_mix_proc.rc",
        &[("procedure main", "procedure main ensures tag == a")],
        &[want(
            Code::ArrayKind,
            At::Edit(0, 0, 31),
            "a",
            "is an array",
        )],
    );
}
