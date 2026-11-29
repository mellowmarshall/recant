//! Procedure contracts (#33 slices 1 and 2, issues #916 and #946;
//! spec/lang/README.md, Contracts) on the real examples that carry them.
//!
//! - Every new code (`R-WF-021` to `R-WF-024`), and the older codes a
//!   clause can give, from one mistake in a real contract or body.
//! - Erasure: each annotated example is the same tree, and lowers to the
//!   same core terms, as its source with the clauses cut out.
//! - The clauses read on the examples' stated runs (their run lines, and
//!   the RFC 8439 section 2.1.1 vector for the quarter round) hold, and fail
//!   on a run whose result is one bit off.
//! - The subject of a template names its parameter words, stand-in structs
//!   and specialized callees apart from the program's names, presumes zero
//!   exactly the slots of the procedures it runs, calls and uncalls one
//!   specialized callee for one argument list, and no template with an
//!   array parameter is proved.
//! - The Stdlib v0 contracts (#946) hold on their kernels' stated runs.

use crate::cases::{At, example, expect, want};
use recant_syntax::ast::{Stmt, StmtKind};
use recant_syntax::contracts::{self, Contracted, Side, Subject, Words};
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
    // exactly pid_step's slots are zero at entry: not main's (i, y, r, u,
    // old_p, excess, _arr), which are open around each call
    let zero: Vec<&str> = sub.zero.iter().map(|&i| names[i]).collect();
    assert_eq!(zero, ["err", "dy", "acc"]);
    lower(&sub.program).unwrap_or_else(|d| panic!("{d:?}"));
}

#[test]
fn no_template_with_an_array_parameter_is_proved() {
    let src = example("scoped/array_mix_proc.rc").replacen(
        "procedure mix(array dst[4], array src[4], key)\n",
        "procedure mix(array dst[4], array src[4], key)\n  ensures key == old(key)\n",
        1,
    );
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let why = c.subject(&c.contracts[0]).expect_err("refused");
    assert!(why.contains("array parameter `dst`"), "{why}");
    assert!(why.contains("over data memory"), "{why}");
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

const BITONIC: &str = "scoped/bitonic8.rc";
const Q16: &str = "scoped/q16_sat.rc";
const BIQUAD: &str = "scoped/iir_biquad_q14.rc";

/// A contract's procedure, `requires` clauses and `ensures` clauses.
type Counts = (&'static str, usize, usize);

/// The Stdlib v0 contracts (#946): (file, the contracts' counts).
const STDLIB: [(&str, &[Counts]); 3] = [
    (BITONIC, &[("bitonic8", 1, 8)]),
    (
        Q16,
        &[("q16_add", 2, 5), ("q16_sub", 2, 5), ("q16_mul", 2, 5)],
    ),
    (BIQUAD, &[("biquad_q14", 10, 11)]),
];

#[test]
fn stdlib_clauses_are_read_then_erased() {
    for (name, procs) in STDLIB {
        let src = example(name);
        let c = contracted(name);
        let got: Vec<(&str, usize, usize)> = (c.contracts.iter())
            .map(|k| {
                let count = |s: Side| k.clauses.iter().filter(|c| c.side == s).count();
                (
                    k.proc.text.as_str(),
                    count(Side::Requires),
                    count(Side::Ensures),
                )
            })
            .collect();
        assert_eq!(got, procs, "{name}");
        let plain = parse_checked(&erased(&src)).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        assert_eq!(c.program.unspanned(), plain.unspanned(), "{name}: the tree");
        assert_eq!(lower(&c.program), lower(&plain), "{name}: the core terms");
    }
}

/// The subject of `proc`'s contract in `c`.
fn subject_of(c: &Contracted, proc: &str) -> Subject {
    let k = c
        .contracts
        .iter()
        .find(|k| k.proc.text == proc)
        .expect("a contract");
    c.subject(k).unwrap_or_else(|e| panic!("{proc}: {e}"))
}

/// Whether every clause of `sub` holds from `entry` to `exit` (store words
/// named as the subject's last ones).
fn all_hold(sub: &Subject, entry: &[u32], exit: &[u32]) -> bool {
    let names = &sub.program.vars[sub.program.vars.len() - entry.len()..];
    let at = |words| Words {
        names,
        words,
        mem: &[],
    };
    (sub.clauses.iter()).all(|k| k.holds(&at(entry), &at(exit)) == Some(true))
}

/// The stated runs that end, of `name`: (start, result).
fn ended(name: &str) -> Vec<(Vec<u32>, Vec<u32>)> {
    let runs = runs(&example(name)).expect("run lines");
    let ok = runs.into_iter().filter_map(|r| match r.want {
        Outcome::Ok(end) => Some((r.start, end)),
        _ => None,
    });
    ok.collect()
}

/// Each stated run's lanes meet `bitonic8`'s contract, and fail it with
/// the first lane past the second, or with hist past 24 bits.
#[test]
fn stated_runs_meet_the_bitonic8_contract() {
    let sub = subject_of(&contracted(BITONIC), "bitonic8");
    let runs = ended(BITONIC);
    assert!(runs.len() >= 5);
    for (start, end) in runs {
        assert!(all_hold(&sub, &start, &end), "{start:x?}");
        let mut off = end.clone();
        off[0] = end[1] + 1;
        assert!(!all_hold(&sub, &start, &off), "{off:x?}");
        let mut off = end.clone();
        off[8] |= 1 << 24;
        assert!(!all_hold(&sub, &start, &off), "{off:x?}");
    }
}

/// Each stated run's `sum`, `diff` and `prod` meet the contracts of
/// `q16_add`, `q16_sub` and `q16_mul`, and fail them with the value one bit
/// off.
#[test]
fn stated_runs_meet_the_q16_contracts() {
    let c = contracted(Q16);
    let runs = ended(Q16);
    assert!(runs.len() >= 8);
    for (k, proc) in ["q16_add", "q16_sub", "q16_mul"].into_iter().enumerate() {
        let sub = subject_of(&c, proc);
        for (start, end) in &runs {
            let entry = [start[0], start[1], 0, 0];
            let exit = [end[0], end[1], end[2 + 2 * k], end[3 + 2 * k]];
            assert!(all_hold(&sub, &entry, &exit), "{proc}: {exit:x?}");
            let off = [exit[0], exit[1], exit[2] ^ 1, exit[3]];
            assert!(!all_hold(&sub, &entry, &off), "{proc}: {off:x?}");
        }
    }
}

/// Each output sample of each stated stream meets `biquad_q14`'s contract
/// on the step's coefficients, inputs and output, and fails it with the
/// output one past the i16 range.
#[test]
fn stated_runs_meet_the_biquad_contract() {
    let c = contracted(BIQUAD);
    let sub = subject_of(&c, "biquad_q14");
    let n = c.program.vars.len();
    let runs = ended(BIQUAD);
    assert!(runs.len() >= 5);
    for (_, end) in runs {
        let (xs, ys) = (&end[n..n + 6], &end[n + 6..n + 12]);
        for i in 2..6 {
            let inputs = [xs[i], xs[i - 1], xs[i - 2], ys[i - 1], ys[i - 2]];
            let entry = [&end[..5], &inputs, &[0]].concat();
            let exit = [&end[..5], &inputs, &[ys[i]]].concat();
            assert!(all_hold(&sub, &entry, &exit), "{exit:x?}");
            let mut off = exit.clone();
            off[10] ^= 1 << 16;
            assert!(!all_hold(&sub, &entry, &off), "{off:x?}");
        }
    }
}

/// The procedures `b` calls and uncalls, at any depth.
fn targets(b: &[Stmt], calls: &mut Vec<String>, uncalls: &mut Vec<String>) {
    for s in b {
        match &s.kind {
            StmtKind::Call(p) => calls.push(p.text.clone()),
            StmtKind::Uncall(p) => uncalls.push(p.text.clone()),
            StmtKind::If { t, f, .. } => {
                targets(t, calls, uncalls);
                targets(f, calls, uncalls);
            }
            StmtKind::Loop { b, r, .. } => {
                targets(b, calls, uncalls);
                targets(r, calls, uncalls);
            }
            _ => {}
        }
    }
}

/// The names of the procedures `sub` adds to `c`'s program, and the
/// procedures its `main` calls and uncalls.
fn added(c: &Contracted, sub: &Subject) -> (Vec<String>, Vec<String>, Vec<String>) {
    let had: Vec<&str> = c
        .program
        .procs
        .iter()
        .map(|p| p.name.text.as_str())
        .collect();
    let new: Vec<String> = (sub.program.procs.iter())
        .map(|p| p.name.text.clone())
        .filter(|p| !had.contains(&p.as_str()))
        .collect();
    let main = sub.program.procs.last().expect("main");
    let (mut calls, mut uncalls) = (Vec::new(), Vec::new());
    targets(&main.body, &mut calls, &mut uncalls);
    (new, calls, uncalls)
}

/// A `call` and the `uncall` that undoes it, with the same arguments, name
/// one specialized callee, emitted into the subject.
#[test]
fn a_call_and_its_uncall_name_one_specialized_callee() {
    let c = contracted(Q16);
    let sub = subject_of(&c, "q16_mul");
    let (new, calls, uncalls) = added(&c, &sub);
    assert_eq!(new, ["mulhi_s__a_b_hi"]);
    assert_eq!((calls, uncalls), (new.clone(), new));
    let c = contracted(BIQUAD);
    let sub = subject_of(&c, "biquad_q14");
    let (new, calls, uncalls) = added(&c, &sub);
    // accumulate once, acc_mac once for each of its five argument lists
    assert_eq!(new.len(), 6, "{new:?}");
    assert_eq!(calls, uncalls);
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0].starts_with("accumulate__f_x0_x1_x2_y1_y2_"),
        "{calls:?}"
    );
    // the slots of biquad_q14 (lo, hi) are zero at entry; main's are not
    let names: Vec<&str> = sub.program.vars.iter().map(|n| n.text.as_str()).collect();
    let zero: Vec<&str> = sub.zero.iter().map(|&i| names[i]).collect();
    assert_eq!(zero, ["lo", "hi"]);
}

/// A template's words, stand-in struct and specialized callees take names
/// the program has not: the declared word `r__f` and the procedures
/// `inc__a` and `r` push them on.
#[test]
fn a_template_takes_names_the_program_has_not() {
    let src = "struct T { f }\nw r__f\nstruct T q\n\nprocedure inc(x)\n  x += 1\n\nprocedure p(a, struct T r)\n  ensures a == old(a) + 1\n  ensures r.f == old(r.f) + 1\n  call inc(a);\n  call inc(r.f)\n\nprocedure inc__a\n  skip\n\nprocedure r\n  skip\n\nprocedure main\n  call p(w, q);\n  call r;\n  call inc__a\n";
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let sub = subject_of(&c, "p");
    let names: Vec<&str> = sub.program.vars.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(names[c.program.vars.len()..], ["a", "r__f_1"]);
    let (new, calls, uncalls) = added(&c, &sub);
    assert_eq!(new, ["inc__a_1", "inc__r__f_1"]);
    assert_eq!(calls, new);
    assert!(uncalls.is_empty());
    lower(&sub.program).unwrap_or_else(|d| panic!("{d:?}"));
}
