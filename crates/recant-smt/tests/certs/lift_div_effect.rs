//! A division chain run as its effect (#548, `rmir_div`): the queries of
//! the lifts with no chain are main's, byte for byte; the effect runs once
//! per chain occurrence on real programs; a near miss of the chain
//! (`lift_div`'s, on a real program) is not matched, so its code is
//! encoded as with the matcher switched off; only a query with an effect
//! has its divisions uninterpreted in its abstract form; and, with Z3, a
//! false lemma leaves the claim unproved.

use crate::grammar::symbol;
use crate::lift_div::each_expr;
use crate::target32::target32_ir::{KERNELS32, OTHERS32, small_modules};
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::rmir_div::{Chains, MARK, guard};
use recant_smt::sim_lift;
use recant_syntax::ast::{BinOp, ExprKind, ShiftOp, Stmt, StmtKind};

/// A certificate's query and its lemmas', as one text (the #548 table's).
fn flat(c: &Certificate, out: &mut String) {
    out.push_str(&c.query);
    for l in &c.lemmas {
        out.push_str("\n;;lemma ");
        out.push_str(&l.name);
        out.push('\n');
        flat(l, out);
    }
}

/// FNV-1a, 64 bits.
fn fnv(c: &Certificate) -> u64 {
    let mut s = String::new();
    flat(c, &mut s);
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |x, b| {
        (x ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The function at `at` of the module `text`, read and lifted.
fn both(text: &str, at: &str) -> (String, Func, Lifted) {
    let sym = symbol(text, at);
    let (_, ir) = small_modules(text)
        .into_iter()
        .find(|(s, _)| *s == sym)
        .expect("the function's module");
    let l = recant_lift::lift(&ir, &sym).unwrap_or_else(|e| panic!("{at}: {e}"));
    let f = llvm_ir::read(&ir, &sym).unwrap_or_else(|e| panic!("{at}: {e}"));
    (sym, f, l)
}

/// Main's hashes (the #548 table, before the effect) of lifts with no
/// division chain: (on RV32IM, the function, `lift-sim` or `lift`).
const PINS: [(bool, &str, &str, u64); 12] = [
    (false, "10crc32_byte(", "lift-sim", 0x1ba2_8fd7_fea6_0ed7),
    (false, "10crc32_byte(", "lift", 0x36ac_7af4_4938_b1a0),
    (false, "10ops_signed(", "lift-sim", 0x86dd_35ca_988f_cc16),
    (false, "10ops_signed(", "lift", 0x9634_87ea_4a85_a939),
    (
        false,
        "3q1610wrap_angle(",
        "lift-sim",
        0xb2b5_9c1d_6109_6122,
    ),
    (false, "3q1610wrap_angle(", "lift", 0x3753_6441_b910_f249),
    (true, "10crc32_byte(", "lift-sim", 0x1ba2_8fd7_fea6_0ed7),
    (true, "10crc32_byte(", "lift", 0x36ac_7af4_4938_b1a0),
    (true, "10ops_signed(", "lift-sim", 0x8fe1_9e34_cfae_6173),
    (true, "10ops_signed(", "lift", 0x0aa7_c165_65e8_0842),
    (true, "3q1610wrap_angle(", "lift-sim", 0x5d00_f2ad_6a4b_c4a5),
    (true, "3q1610wrap_angle(", "lift", 0x6195_e58a_0f63_3bc6),
];

/// The certificate `kind` of `(f, l)`, named `sym` (as the table's).
fn built(sym: &str, f: &Func, l: &Lifted, kind: &str) -> Certificate {
    match kind {
        "lift-sim" => sim_lift::lift(f, l, sym).expect("lift-sim"),
        _ => {
            let c = l.checked().expect("checked");
            cert_lift::lift(f, &c, &Io::of(l), sym).expect("lift")
        }
    }
}

/// The `lift-sim` and `lift` queries of six lifts with no division chain,
/// on both targets, are main's byte for byte (with their lemmas).
#[test]
fn queries_of_lifts_with_no_chain_are_mains() {
    for (rv32, at, kind, want) in PINS {
        let text = match rv32 {
            true => KERNELS32,
            false => crate::support::ir::ir_host(),
        };
        let (sym, f, l) = both(text, at);
        assert!(Chains::of(&f, &l).is_none(), "{at}: no chain");
        let got = fnv(&built(&sym, &f, &l, kind));
        assert_eq!(got, want, "{at} {kind} (RV32IM {rv32}): {got:#x}");
    }
}

/// Does `st` start at `j` of `body` (statements compared without their
/// positions, as the structural check compares them)?
fn at(body: &[Stmt], j: usize, st: &[Stmt]) -> bool {
    body.get(j..j + st.len())
        .is_some_and(|got| got.iter().zip(st).all(|(a, b)| a.kind == b.kind))
}

/// How many times the steps of a chain of `steps` occur in `body` and the
/// arms and loop bodies under it.
fn occurrences(body: &[Stmt], steps: &[Vec<Stmt>]) -> usize {
    let here = (0..body.len())
        .filter(|&j| steps.iter().any(|s| at(body, j, s)))
        .count();
    let under: usize = body
        .iter()
        .map(|x| match &x.kind {
            StmtKind::If { t, f, .. } => occurrences(t, steps) + occurrences(f, steps),
            StmtKind::Loop { b, r, .. } => occurrences(b, steps) + occurrences(r, steps),
            _ => 0,
        })
        .sum();
    here + under
}

/// The steps of each chain the structural check matched.
fn steps(f: &Func, l: &Lifted) -> Vec<Vec<Stmt>> {
    check(f, l)
        .expect("lift-struct")
        .chains
        .into_iter()
        .map(|c| c.steps)
        .collect()
}

/// The words a query defines as a chain's effect (after its `(reset)`:
/// the premises' check has the same definitions).
fn wrapped(q: &str) -> usize {
    q[q.find("(reset)").unwrap_or(0)..]
        .lines()
        .filter(|l| l.starts_with("(define-fun w"))
        .filter_map(|l| l.split_once("(_ BitVec 32) (ite g")?.1.split_once(' '))
        .filter(|(_, rest)| {
            let rest = rest
                .strip_prefix("((_ zero_extend ")
                .map_or(*rest, |r| r.split_once(") ").map_or(r, |(_, x)| x));
            rest.starts_with("(bvudiv ") || rest.starts_with("(bvurem ")
        })
        .count()
}

/// On the real `ops_divide` (both targets), `gcd_euclid` and `adler32`:
/// the whole-run `lift` runs each chain occurrence of the program (the
/// compute half's and the uncompute half's) as its effect once, two
/// wrapped words each; in every query each wrapped word is a counted one
/// (whose chain's lemmas the certificate carries); `lift-sim` runs at
/// least the compute half's occurrences.
#[test]
fn the_effect_runs_once_per_chain_occurrence() {
    let gaps32 = OTHERS32[1].1;
    let suite32 = OTHERS32[0].1;
    let host = crate::support::gaps_ir();
    for (text, at, whole) in [
        (gaps32, "10ops_divide(", true),
        (host, "10ops_divide(", true),
        (suite32, "10gcd_euclid(", false),
    ] {
        let (sym, f, l) = both(text, at);
        let st = steps(&f, &l);
        let body = &l.program.procs[0].body;
        let n = (body.len() - l.outputs.len()) / 2;
        let chains = Chains::of(&f, &l).expect("chains");
        let sim = sim_lift::lift_with(&f, &l, &sym, Some(&chains)).expect("lift-sim");
        assert_eq!(wrapped(&sim.query), chains.words(), "{at} lift-sim");
        assert!(
            chains.runs() >= occurrences(&body[..n], &st),
            "{at} lift-sim"
        );
        assert!(sim.query.contains(MARK) && !sim.lemmas.is_empty(), "{at}");
        println!(
            "{at}: lift-sim ran {} effects, {} words",
            chains.runs(),
            chains.words()
        );
        if whole {
            let chains = Chains::of(&f, &l).expect("chains");
            let c = l.checked().expect("checked");
            let lift =
                cert_lift::lift_with(&f, &c, &Io::of(&l), &sym, Some(&chains)).expect("lift");
            assert_eq!(chains.runs(), occurrences(body, &st), "{at} lift");
            assert_eq!(wrapped(&lift.query), 2 * chains.runs(), "{at} lift");
            assert_eq!(chains.words(), 2 * chains.runs(), "{at} lift");
            println!("{at}: lift ran {} effects", chains.runs());
        }
    }
    let caps = [("data.0", 1)];
    let sym = symbol(suite32, crate::target32::target32_ir::UPDATE);
    let f = llvm_ir::read_with(suite32, &sym, &caps).expect("read");
    let l = recant_lift::lift_with(suite32, &sym, &caps).expect("lift");
    let chains = Chains::of(&f, &l).expect("chains");
    let sim = sim_lift::lift_with(&f, &l, &sym, Some(&chains)).expect("lift-sim");
    assert_eq!(wrapped(&sim.query), chains.words(), "adler32 lift-sim");
    assert!(chains.runs() >= 2, "adler32: both chains");
}

/// `l` with its compute half changed by `change`, the body rebuilt
/// `C; out ^= r; inv(C)` and the module lowered again.
fn mutated(l: &Lifted, change: &dyn Fn(&mut Vec<Stmt>)) -> Lifted {
    let mut l = l.clone();
    let body = &l.program.procs[0].body;
    let half = (body.len() - 1) / 2;
    let mut c = body[..half].to_vec();
    let copy = body[half].clone();
    change(&mut c);
    let mut body = c.clone();
    body.push(copy);
    body.extend(inv(&c).expect("no burn"));
    l.program.procs[0].body = body;
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

/// The names of `lift_div`'s near misses of a chain's steps.
const MISSES: [&str; 5] = [
    "a step missing",
    "a carry at the bit above its own",
    "a take of the bit above its own",
    "b > R >> i for R >> i >= b",
    "two steps swapped",
];

/// The statement list, in `c` or in an arm or a loop body under it, that
/// holds the chain `st`, and where.
fn holding<'c>(c: &'c mut Vec<Stmt>, st: &[Stmt]) -> Option<(&'c mut Vec<Stmt>, usize)> {
    if let Some(j) = (0..c.len()).find(|&j| at(c, j, st)) {
        return Some((c, j));
    }
    for x in c.iter_mut() {
        let lists: Vec<&mut Vec<Stmt>> = match &mut x.kind {
            StmtKind::If { t, f, .. } => vec![t, f],
            StmtKind::Loop { b, r, .. } => vec![b, r],
            _ => continue,
        };
        for l in lists {
            if let Some(found) = holding(l, st) {
                return Some(found);
            }
        }
    }
    None
}

/// Near miss `k` ([`MISSES`]) made at the carry of bit 3 of the chain `st`
/// in `c`, and alike at its twin in the undo (`lift_div`'s tests).
fn miss(k: usize, c: &mut Vec<Stmt>, st: &[Stmt]) {
    let (c, at) = holding(c, st).expect("the chain in the compute half");
    let w = (st.len() - 1) / 2;
    let j = at + 1 + 2 * (w - 1 - 3);
    let copy = at + st.len();
    let twin = |j: usize| 2 * copy - j;
    let mut each = |js: [usize; 2], f: &mut dyn FnMut(&mut recant_syntax::ast::Expr)| {
        for j in js {
            if let StmtKind::Update { e, .. } = &mut c[j].kind {
                each_expr(e, f);
            }
        }
    };
    match k {
        0 => {
            c.remove(twin(j));
            c.remove(j);
        }
        1 => each([j, twin(j)], &mut |e| {
            if let ExprKind::Shift(ShiftOp::Right, _, k) = &mut e.kind {
                *k += 1;
            }
        }),
        2 => each([j + 1, twin(j + 1)], &mut |e| {
            if let ExprKind::Lit(k) = &mut e.kind {
                *k <<= 1;
            }
        }),
        3 => each([j, twin(j)], &mut |e| {
            if let ExprKind::Bin(BinOp::Lt, a, b) = &mut e.kind {
                std::mem::swap(a, b);
            }
        }),
        _ => {
            c.swap(j, j + 1);
            c.swap(twin(j), twin(j + 1));
        }
    }
}

/// Each `lift_div` near miss of the chain, made on the real RV32IM
/// `panic_divide` (one 8-bit chain) with the chain's twin in the undo
/// changed alike: with the real program's chains, nothing is matched, and
/// the `lift-sim` and whole-run `lift` queries are those with the matcher
/// switched off. The program as rustc wrote it runs its chain as its
/// effect.
#[test]
fn near_misses_of_the_chain_are_not_matched() {
    let (sym, f, l) = both(OTHERS32[1].1, "12panic_divide(");
    let st = steps(&f, &l).remove(0);
    let queries = |l: &Lifted, d: Option<&Chains>| {
        let c = l.checked().expect("checked");
        (
            sim_lift::lift_with(&f, l, &sym, d).expect("lift-sim").query,
            cert_lift::lift_with(&f, &c, &Io::of(l), &sym, d)
                .expect("lift")
                .query,
        )
    };
    // as rustc wrote it, the chain runs as its effect
    let real = Chains::of(&f, &l).expect("chains");
    assert_ne!(queries(&l, Some(&real)), queries(&l, None), "panic_divide");
    assert!(real.runs() > 0);
    for (k, what) in MISSES.iter().enumerate() {
        let m = mutated(&l, &|c| miss(k, c, &st));
        assert!(check(&f, &m).is_err(), "{what}: lift-struct refuses it");
        let d = Chains::of(&f, &l).expect("chains");
        assert_eq!(queries(&m, Some(&d)), queries(&m, None), "{what}: matched");
        assert_eq!(d.runs(), 0, "{what}");
        println!("near miss not matched: {what}");
    }
}

/// The guard of an effect states every premise of the lemmas and of the
/// induction: the divisor not 0, both operands below `2^w` (below 32
/// bits), the scratch words 0.
#[test]
fn the_effects_guard_states_its_premises() {
    let g = guard(16, ("a", "b"), ("r", "q"));
    for part in [
        "(not (= b (_ bv0 32)))",
        "(bvult a (_ bv65536 32))",
        "(bvult b (_ bv65536 32))",
        "(= r (_ bv0 32))",
        "(= q (_ bv0 32))",
    ] {
        assert!(g.contains(part), "{part} in {g}");
    }
    let g = guard(32, ("a", "b"), ("r", "q"));
    assert!(
        g.contains("(not (= b (_ bv0 32)))") && !g.contains("bvult"),
        "{g}"
    );
}

/// Only a query with an effect has its divisions uninterpreted in its
/// abstract form: the real RV32IM `ops_divide`'s whole-run `lift` with the
/// matcher switched off keeps `bvudiv` there; with it, the divisions of
/// its operands are `div_q<w>`.
#[test]
fn only_a_query_with_an_effect_abstracts_its_divisions() {
    use recant_smt::smtlib::abstract_products;
    let (sym, f, l) = both(OTHERS32[1].1, "10ops_divide(");
    let c = l.checked().expect("checked");
    let plain = cert_lift::lift_with(&f, &c, &Io::of(&l), &sym, None).expect("lift");
    assert!(!plain.query.contains(MARK) && plain.query.contains("(bvudiv "));
    let abs = abstract_products(&plain.query).expect("products");
    assert!(
        !abs.contains("div_q") && !abs.contains("div_r"),
        "no effect"
    );
    let d = Chains::of(&f, &l).expect("chains");
    let marked = cert_lift::lift_with(&f, &c, &Io::of(&l), &sym, Some(&d)).expect("lift");
    let abs = abstract_products(&marked.query).expect("products");
    assert!(
        abs.contains("(declare-fun div_q32 ") && abs.contains("(div_q16 "),
        "effect"
    );
}

/// With Z3: the RV32IM `ops_divide`'s whole-run `lift` with one attached
/// step lemma replaced by a false one (its `floor` premise dropped, which
/// Z3 refutes) is not proved: `Unknown("lemma …")`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_false_lemma_leaves_the_claim_unproved() {
    let z3 = crate::support::z3();
    let (sym, f, l) = both(OTHERS32[1].1, "10ops_divide(");
    let c = l.checked().expect("checked");
    let mut lift = cert_lift::lift(&f, &c, &Io::of(&l), &sym).expect("lift");
    let k = lift
        .lemmas
        .iter()
        .position(|x| x.name.contains("step 7/32"))
        .expect("a step lemma");
    let q = &lift.lemmas[k].query;
    let floor = q
        .lines()
        .rev()
        .find(|x| x.ends_with(":named floor))"))
        .expect("its floor premise")
        .to_string();
    lift.lemmas[k].query = q.replace(&format!("{floor}\n"), "");
    let v = recant_smt::cert::prove(&z3, &lift.lemmas[k]).expect("z3");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
    let v = recant_smt::cert::prove(&z3, &lift).expect("z3");
    match &v.outcome {
        Outcome::Unknown(why) if why.starts_with("lemma ") => println!("{why}"),
        o => panic!("{o:?}"),
    }
}
