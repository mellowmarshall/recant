//! Procedure contracts: erasure, main-run checks, and template subjects.

use crate::cases::example;
use crate::contracts_stdlib::{BIQUAD, Q16};
use recant_ast::ast::{Stmt, StmtKind};
use recant_ast::contracts::{Contracted, Region, Side, Subject, Words};
use recant_ast::lower::lower;
use recant_ast::runs::{Outcome, runs};
use recant_syntax::contracts;
use recant_syntax::{parse, parse_checked};

pub(super) const POPCOUNT: &str = "scoped/popcount.rc";
pub(super) const FIR: &str = "scoped/fir.rc";
pub(super) const CHACHA: &str = "scoped/chacha_qr_proc.rc";
pub(super) const PID: &str = "scoped/pid_struct.rc";
pub(super) const FIR_ARRAY: &str = "scoped/fir_array.rc";
pub(super) const MIX: &str = "scoped/array_mix_proc.rc";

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

pub(super) fn contracted(name: &str) -> Contracted {
    contracts::parse(&example(name)).unwrap_or_else(|d| panic!("{name}: {d:?}"))
}

/// `src` with its contract clauses cut out (a clause and the lines that
/// continue it, indented past the body's two spaces).
pub(super) fn erased(src: &str) -> String {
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

/// The subject of `proc`'s contract in `c`.
pub(super) fn subject_of(c: &Contracted, proc: &str) -> Subject {
    let k = c
        .contracts
        .iter()
        .find(|k| k.proc.text == proc)
        .expect("a contract");
    c.subject(k).unwrap_or_else(|e| panic!("{proc}: {e}"))
}

/// Whether every clause of `sub` holds from `entry` to `exit` (store words
/// named as the subject's last ones).
pub(super) fn all_hold(sub: &Subject, entry: &[u32], exit: &[u32]) -> bool {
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
pub(super) fn ended(name: &str) -> Vec<(Vec<u32>, Vec<u32>)> {
    let runs = runs(&example(name)).expect("run lines");
    let ok = runs.into_iter().filter_map(|r| match r.want {
        Outcome::Ok(end) => Some((r.start, end)),
        _ => None,
    });
    ok.collect()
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
pub(super) fn holds_on_runs(name: &str, flip: usize) {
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
