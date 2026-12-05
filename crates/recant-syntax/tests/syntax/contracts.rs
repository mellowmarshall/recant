//! Procedure contracts (#33 slices 1 to 3, issues #916, #946 and #957;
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
//!   specialized callee for one argument list, and gives each array
//!   parameter its own region of data memory past every other array.
//! - The Stdlib v0 contracts (#946, #976) and the array contracts (#957)
//!   hold on their kernels' stated runs; `old(a[e])` reads `e` at entry.

use crate::cases::{At, example, expect, want};
use recant_ast::ast::{Stmt, StmtKind};
use recant_ast::contracts::{Contracted, Region, Side, Subject, Words};
use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_ast::runs::{Outcome, runs};
use recant_syntax::contracts;
use recant_syntax::{parse, parse_checked};

const POPCOUNT: &str = "scoped/popcount.rc";
const FIR: &str = "scoped/fir.rc";
const CHACHA: &str = "scoped/chacha_qr_proc.rc";
const PID: &str = "scoped/pid_struct.rc";
const FIR_ARRAY: &str = "scoped/fir_array.rc";
const MIX: &str = "scoped/array_mix_proc.rc";

/// The examples that carry contracts: (file, procedure, requires clauses,
/// ensures clauses).
const ANNOTATED: [(&str, &str, usize, usize); 6] = [
    (POPCOUNT, "main", 0, 4),
    (FIR, "main", 0, 1),
    (CHACHA, "qr", 0, 4),
    (PID, "pid_step", 3, 5),
    (FIR_ARRAY, "main", 1, 11),
    (MIX, "mix", 0, 9),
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
            arrays: &sub.arrays,
        };
        let all = |end: &[u32]| {
            let exit = Words {
                names,
                words: &end[..n],
                mem: &end[n..],
                arrays: &sub.arrays,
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
    holds_on_runs(FIR_ARRAY, 0);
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
        arrays: &sub.arrays,
    };
    let holds = |end: &[u32]| {
        let exit = Words {
            names,
            words: end,
            mem: &[],
            arrays: &sub.arrays,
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

/// The regions of `sub`: (array, base, length).
fn regions(sub: &Subject) -> Vec<(&str, u32, u32)> {
    (sub.arrays.iter())
        .map(|r| (r.name.as_str(), r.base, r.len))
        .collect()
}

/// `mix`'s template: a region for each array parameter past the declared
/// arrays `a` (m[0..4]) and `b` (m[4..8]), so no two share a word; its
/// scalar parameter a store word; exactly its slots zero at entry.
#[test]
fn a_template_gives_each_array_parameter_its_own_region() {
    let c = contracted(MIX);
    let sub = subject_of(&c, "mix");
    let got = regions(&sub);
    assert_eq!(
        got,
        [("a", 0, 4), ("b", 4, 4), ("dst", 8, 4), ("src", 12, 4)]
    );
    for (k, &(_, base, len)) in got.iter().enumerate() {
        let next = got.get(k + 1).map_or(16, |r| r.1);
        assert_eq!(base + len, next, "the regions are disjoint and adjacent");
    }
    let names: Vec<&str> = sub.program.vars.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(names[c.program.vars.len()..], ["key"]);
    let zero: Vec<&str> = sub.zero.iter().map(|&i| names[i]).collect();
    assert_eq!(zero, ["i", "t", "_arr", "_arr_1"]);
    lower(&sub.program).unwrap_or_else(|d| panic!("{d:?}"));
}

/// A template array takes a name the program has not: the procedure
/// `dst` pushes the region of `dst` to `dst_1`, and the clauses follow.
#[test]
fn a_template_array_takes_a_name_the_program_has_not() {
    let src = example(MIX).replacen(
        "procedure main",
        "procedure dst\n  skip\n\nprocedure main",
        1,
    );
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let sub = subject_of(&c, "mix");
    let got = regions(&sub);
    assert_eq!(
        got,
        [("a", 0, 4), ("b", 4, 4), ("dst_1", 8, 4), ("src", 12, 4)]
    );
    let text = format!("{:?}", sub.clauses);
    assert!(text.contains("Elem(\"dst_1\""), "{text}");
    assert!(!text.contains("Elem(\"dst\""), "{text}");
}

/// Each stated run's last call, `mix(b, a, k)`, meets `mix`'s contract
/// on `b` and `a`, and fails it with `b[3]` or `a[0]` one bit off.
#[test]
fn stated_runs_meet_the_mix_contract() {
    let c = contracted(MIX);
    let sub = subject_of(&c, "mix");
    let n = c.program.vars.len();
    let names = &sub.program.vars[n..];
    let region = |name: &str, base| Region {
        name: name.to_string(),
        base,
        len: 4,
    };
    let arrays = [region("dst", 4), region("src", 0)];
    let runs = ended(MIX);
    assert!(runs.len() >= 2);
    for (start, end) in runs {
        let holds = |exit: &[u32]| {
            let at = |w: &[u32]| (vec![w[0]], w[n..].to_vec());
            let ((ew, em), (xw, xm)) = (at(&start), at(exit));
            let entry = Words {
                names,
                words: &ew,
                mem: &em,
                arrays: &arrays,
            };
            let exit = Words {
                names,
                words: &xw,
                mem: &xm,
                arrays: &arrays,
            };
            (sub.clauses.iter()).all(|k| k.holds(&entry, &exit) == Some(true))
        };
        assert!(holds(&end), "{end:x?}");
        for w in [n + 7, n] {
            let mut off = end.clone();
            off[w] ^= 1;
            assert!(!holds(&off), "word {w} one bit off");
        }
    }
}

/// `old(a[k])` reads `a` and `k` at entry: after `k += 1` it is `a[0]`,
/// not `a[1]`; `a[k]` reads them at exit, and past the array it has no
/// word.
#[test]
fn old_reads_an_element_and_its_index_at_entry() {
    let src = "k\narray a[2]\n\nprocedure main\n  requires k == 0\n  ensures old(a[k]) == a[0]\n  ensures a[k] == 9\n  k += 1\n";
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let sub = c.subject(&c.contracts[0]).expect("a subject");
    let names = &sub.program.vars;
    let mem = [7, 9];
    let at = |words: &'static [u32]| Words {
        names,
        words,
        mem: &mem,
        arrays: &sub.arrays,
    };
    let entry = at(&[0]);
    let holds = |k: &'static [u32]| {
        (sub.clauses.iter())
            .map(|c| c.holds(&entry, &at(k)))
            .collect::<Vec<_>>()
    };
    assert_eq!(holds(&[1]), [Some(true), Some(true), Some(true)]);
    assert_eq!(holds(&[2]), [Some(true), Some(true), None]);
    assert_eq!(holds(&[0]), [Some(true), Some(true), Some(false)]);
}

#[test]
fn an_array_element_in_a_statement_is_refused() {
    expect(
        FIR_ARRAY,
        &[("y += sx * sh;", "y += x[i] * sh;")],
        &[want(
            Code::MemoryRead,
            At::Edit(0, 0, 14),
            "x[i]",
            "`a[e]` is not a value in a statement",
        )],
    );
}

#[test]
fn old_of_an_element_in_a_requires_clause_is_misplaced() {
    expect(
        FIR_ARRAY,
        &[("requires tap < 4", "requires old(x[tap]) < 4")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 12),
            "old(x[tap])",
            "entry state already",
        )],
    );
}

#[test]
fn an_element_of_a_scalar_or_undeclared_name_is_refused() {
    expect(
        FIR_ARRAY,
        &[("ensures tap == old(tap)", "ensures tap == y[0]")],
        &[want(
            Code::ArrayKind,
            At::Edit(0, 0, 18),
            "y",
            "is a scalar variable, not an array",
        )],
    );
    expect(
        FIR_ARRAY,
        &[("ensures tap == old(tap)", "ensures tap == q[0]")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 18),
            "q",
            "neither a parameter",
        )],
    );
}

/// A parameterized procedure's contract cannot read an element of a
/// declared array: a call may pass the array as an argument.
#[test]
fn a_declared_array_is_out_of_a_parameterized_contract() {
    expect(
        MIX,
        &[("ensures key == old(key)", "ensures key == a[0]")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 18),
            "a",
            "a call may pass it",
        )],
    );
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

const CRC: &str = "scoped/crc32_byte.rc";
const SIP: &str = "scoped/siphash_round.rc";
const FFT: &str = "scoped/fft_bfly_q15.rc";
const EKF: &str = "scoped/ekf_1d_q16.rc";

/// The Stdlib v0 contracts (#946, #976): (file, the contracts' counts).
const STDLIB: [(&str, &[Counts]); 7] = [
    (BITONIC, &[("bitonic8", 1, 8)]),
    (
        Q16,
        &[("q16_add", 2, 5), ("q16_sub", 2, 5), ("q16_mul", 2, 5)],
    ),
    (BIQUAD, &[("biquad_q14", 10, 11)]),
    (CRC, &[("crc32_byte", 0, 3)]),
    (SIP, &[("sip_round", 0, 4)]),
    (FFT, &[("main", 10, 11)]),
    (EKF, &[("kf_estimate", 4, 6), ("kf_variance", 2, 4)]),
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
        arrays: &sub.arrays,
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

/// Whether `sub`'s `requires` clauses hold at `entry`, and if they do,
/// whether its `ensures` clauses hold from `entry` to `exit` (store words
/// named as the subject's last ones).
fn in_domain_holds(sub: &Subject, entry: &[u32], exit: &[u32]) -> Option<bool> {
    let names = &sub.program.vars[sub.program.vars.len() - entry.len()..];
    let at = |words| Words {
        names,
        words,
        mem: &[],
        arrays: &sub.arrays,
    };
    let (entry, exit) = (at(entry), at(exit));
    let side = |s: Side| sub.clauses.iter().filter(move |k| k.side == s);
    let req = side(Side::Requires).all(|k| k.holds(&entry, &exit) == Some(true));
    req.then(|| side(Side::Ensures).all(|k| k.holds(&entry, &exit) == Some(true)))
}

/// The template words of `proc`'s contract in `name`.
fn template_words(name: &str, proc: &str) -> Vec<String> {
    let c = contracted(name);
    let sub = subject_of(&c, proc);
    let n = c.program.vars.len();
    (sub.program.vars[n..].iter())
        .map(|v| v.text.clone())
        .collect()
}

/// The eight bit steps of `crc32_byte`, as its body runs them.
fn crc_byte(reg: u32, byte: u32) -> u32 {
    let mut r = reg ^ (byte & 0xFF);
    for _ in 0..8 {
        r = if r & 1 == 1 {
            (r >> 1) ^ 0xEDB8_8320
        } else {
            r >> 1
        };
    }
    r
}

/// Each call of `crc32_byte` on the stated messages meets its contract
/// (the Sarwate table form) and fails it with the register one bit off;
/// the calls end at the stated register and count.
#[test]
fn stated_runs_meet_the_crc32_byte_contract() {
    let c = contracted(CRC);
    let sub = subject_of(&c, "crc32_byte");
    assert_eq!(
        template_words(CRC, "crc32_byte"),
        ["st__reg", "st__count", "byte_1"]
    );
    let n = c.program.vars.len();
    let runs = ended(CRC);
    assert_eq!(runs.len(), 2);
    for (start, end) in runs {
        let (mut reg, mut count) = (0xFFFF_FFFF, 0);
        for &byte in &start[n..n + 4] {
            let next = crc_byte(reg, byte);
            let (entry, exit) = ([reg, count, byte], [next, count + 1, byte]);
            assert_eq!(in_domain_holds(&sub, &entry, &exit), Some(true));
            for bit in [0, 31] {
                let off = [next ^ 1 << bit, count + 1, byte];
                assert_eq!(in_domain_holds(&sub, &entry, &off), Some(false));
            }
            (reg, count) = (next, count + 1);
        }
        assert_eq!([reg, count], end[..2], "the stated register and count");
    }
}

/// One SipRound on (v0, v1, v2, v3).
fn sip_round(v: [u32; 4]) -> [u32; 4] {
    let [mut v0, mut v1, mut v2, mut v3] = v;
    v0 = v0.wrapping_add(v1);
    v1 = v1.rotate_left(5) ^ v0;
    v0 = v0.rotate_left(16);
    v2 = v2.wrapping_add(v3);
    v3 = v3.rotate_left(8) ^ v2;
    v0 = v0.wrapping_add(v3);
    v3 = v3.rotate_left(7) ^ v0;
    v2 = v2.wrapping_add(v1);
    v1 = v1.rotate_left(13) ^ v2;
    v2 = v2.rotate_left(16);
    [v0, v1, v2, v3]
}

/// Each of the two rounds of each stated compression meets `sip_round`'s
/// contract (the inverse round) and fails it with any exit word one bit
/// off; the rounds give the stated digest word.
#[test]
fn stated_runs_meet_the_sip_round_contract() {
    let sub = subject_of(&contracted(SIP), "sip_round");
    assert_eq!(
        template_words(SIP, "sip_round"),
        ["s__v0", "s__v1", "s__v2", "s__v3"]
    );
    let runs = ended(SIP);
    assert_eq!(runs.len(), 2);
    for (start, end) in runs {
        let [k0, k1, msg] = [start[4], start[5], start[6]];
        let mut v = [k0, k1, k0 ^ 0x6c79_6765, k1 ^ 0x7465_6462 ^ msg];
        for _ in 0..2 {
            let next = sip_round(v);
            assert_eq!(in_domain_holds(&sub, &v, &next), Some(true));
            for w in 0..4 {
                let mut off = next;
                off[w] ^= 1 << (7 * w);
                assert_eq!(in_domain_holds(&sub, &v, &off), Some(false), "{w}");
            }
            v = next;
        }
        assert_eq!(v[1] ^ v[3], end[7], "the stated digest word");
    }
}

/// Each stated butterfly meets `main`'s contract and fails it with an
/// input changed or an output past the Q15 range.
#[test]
fn stated_runs_meet_the_butterfly_contract() {
    holds_on_runs(FFT, 0);
    let c = contracted(FFT);
    let sub = subject_of(&c, "main");
    let names = &c.program.vars;
    let runs = ended(FFT);
    assert_eq!(runs.len(), 4);
    for (start, end) in runs {
        let at = |words: &[u32]| -> bool {
            let w = |words| Words {
                names,
                words,
                mem: &[],
                arrays: &sub.arrays,
            };
            let (entry, exit) = (w(&start), w(words));
            (sub.clauses.iter()).all(|k| k.holds(&entry, &exit) == Some(true))
        };
        let holds = |exit: &[u32]| at(exit);
        assert!(holds(&end), "{end:?}");
        for w in 6..10 {
            let mut off = end.clone();
            off[w] ^= 1 << 16;
            assert!(!holds(&off), "output {w} past the Q15 range");
        }
    }
}

/// The steady-state gain, 1 - K, the process noise and K^2 R of
/// `ekf_1d_q16.rc`, in Q16.16.
const EKF_K: i64 = 14464;
const EKF_OMK: u64 = 51072;
const EKF_Q: u32 = 1024;
const EKF_KKR: u32 = 798;

/// One Kalman step on Q16.16 words: the next (x, p) from (x, p, u, z).
fn ekf_step(x: u32, p: u32, u: u32, z: u32) -> (u32, u32) {
    let xp = x.wrapping_add(u);
    let nu = i64::from(z.wrapping_sub(xp) as i32);
    let nx = xp.wrapping_add(((EKF_K * nu) >> 16) as u32);
    let mulq = |v: u32| ((EKF_OMK * u64::from(v)) >> 16) as u32;
    let np = mulq(mulq(p.wrapping_add(EKF_Q))).wrapping_add(EKF_KKR);
    (nx, np)
}

/// Each step of each stated stream is the Q16.16 Kalman step, and, in
/// the contracts' domain (every step but the boundary stream's second,
/// from x = -10960.0), meets the contracts of `kf_estimate` and
/// `kf_variance`, which fail with the next estimate's sign bit or the
/// next variance's bit 30 flipped.
#[test]
fn stated_runs_meet_the_ekf_contracts() {
    let c = contracted(EKF);
    let est = subject_of(&c, "kf_estimate");
    let var = subject_of(&c, "kf_variance");
    assert_eq!(
        template_words(EKF, "kf_estimate"),
        ["x", "u_1", "z_1", "nx"]
    );
    assert_eq!(template_words(EKF, "kf_variance"), ["p", "np"]);
    let n = c.program.vars.len();
    let runs = ended(EKF);
    assert_eq!(runs.len(), 5);
    let (mut estimates, mut variances) = (0, 0);
    for (_, end) in runs {
        let m = &end[n..];
        let (xs, ps, us, zs) = (&m[..13], &m[13..26], &m[26..38], &m[38..50]);
        for i in 0..12 {
            let (x, p, u, z) = (xs[i], ps[i], us[i], zs[i]);
            let (nx, np) = (xs[i + 1], ps[i + 1]);
            assert_eq!(ekf_step(x, p, u, z), (nx, np), "step {i}");
            let entry = [x, u, z, 0];
            if let Some(ok) = in_domain_holds(&est, &entry, &[x, u, z, nx]) {
                assert!(ok, "step {i}: {entry:x?} -> {nx:x}");
                let off = [x, u, z, nx ^ 1 << 31];
                assert_eq!(in_domain_holds(&est, &entry, &off), Some(false));
                estimates += 1;
            }
            let held = in_domain_holds(&var, &[p, 0], &[p, np]);
            assert_eq!(held, Some(true), "step {i}: {p} -> {np}");
            let off = in_domain_holds(&var, &[p, 0], &[p, np ^ 1 << 30]);
            assert_eq!(off, Some(false));
            variances += 1;
        }
    }
    assert_eq!(variances, 60, "every step's variance is in the domain");
    assert_eq!(estimates, 59, "the steps in the estimate's domain");
}
