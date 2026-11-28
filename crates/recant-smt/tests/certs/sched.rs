//! Live Z3 `QF_BV` equivalence certificates (`recant_smt::rewrite_cert::rewrite`)
//! for Pass 3, slices 1 to 3 reversible R-MIR DAG scheduling
//! (`recant_opt::sched`, issues #879, #909, #920, #27, #36, #12).
//!
//! A changed block that holds a call is certified with its callees inlined
//! (`recant_smt::rmir::encode`): Pass 3 slice 2 moves updates across calls
//! by exact callee footprints, which the rewrite certificate's opaque call
//! outcomes (every slot havocked) cannot see.
//!
//! A changed assertion-diamond chain (Pass 3 slice 3, #920) moves updates
//! between blocks, so it is certified as one standalone procedure (its
//! blocks and arms, entered at its first head and left at its last tail):
//! from the same free store (and, with memory or flag instructions, the same
//! free data memory and its entry park flags: `QF_ABV`), both chains end or
//! stop alike, with the same stop code and, when they end, the same words,
//! flags, and memory. Callees are inlined; a chain whose callee holds a loop
//! is cut at its calls instead, one certificate per piece (a call's outcome
//! is a function of its words, so equal pieces give equal chains).
//!
//! - Tier 1 builds and validates balanced `QF_BV` certificates for every Pass 3
//!   scheduled real program without invoking Z3.
//! - Tier 3 (`#[ignore = "needs Z3: scripts/smt/setup.sh"]`, automatically
//!   selected by `scripts/ship/tier3-solver.sh`) proves every changed block of
//!   every Pass 3 scheduled real program in live Z3 (`UNSAT`) and refutes real
//!   dependency-breaking schedule mutations (`SAT` + concrete counterexample
//!   confirmed by the R-MIR interpreter).

use crate::pebble::pebble_fixtures;
use crate::proofs::prove_all;
use crate::rewrite::{certs, changed_by};
use crate::support::opt_programs::Real;
use crate::support::z3;
use recant_lift_kernels::crc32::POLY;
use recant_mir::interp::run;
use recant_mir::ir::{Block, Dir, Expr, FlagOp, Instr, Link, Module, Proc, Value};
use recant_mir::wf;
use recant_opt::sched::calls::Footprints;
use recant_opt::sched::dag::{Dag, HazardKind};
use recant_opt::sched::guards::{self, Chain};
use recant_opt::sched::schedule;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::machine::{self, Mem};
use recant_smt::model::Val;
use recant_smt::rmir::{EncodeError, Start, Target, encode, encode_machine};
use recant_smt::smtlib::{Script, Sort, and, app, eq, not};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");

/// #44 Stdlib v0 kernels (Pass 3 slice 2, #909).
const STDLIB: [(&str, &str); 5] = [
    (
        "crc32_byte",
        include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc"),
    ),
    (
        "siphash_round",
        include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc"),
    ),
    (
        "pid_struct",
        include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc"),
    ),
    (
        "fir_array",
        include_str!("../../../../spec/lang/examples/scoped/fir_array.rc"),
    ),
    (
        "popcount",
        include_str!("../../../../spec/lang/examples/scoped/popcount.rc"),
    ),
];

/// Two independent RFC 8439 ChaCha20 quarter rounds in one block (column ILP).
const DUAL_CHACHA_QR: &str = include_str!("../../../recant-opt/tests/fixtures/dual_chacha_qr.rc");

fn lowered(src: &str) -> Module {
    let parsed = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

/// Real CRC-32 bit-step kernel reused from single-source `pebble_fixtures::step`.
fn crc_step_module() -> Module {
    recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses crc step")
}

/// Every real program (from `opt_programs::real_programs()` plus the dual-lane
/// ChaCha20 quarter round and CRC-32 step) changed by `recant_opt::sched::schedule`.
fn scheduled_changed() -> Vec<(String, Module, Module)> {
    let mut out: Vec<(String, Module, Module)> = changed_by(&|m| schedule(m).0)
        .into_iter()
        .map(|(p, o): (Real, Module)| (p.name, p.module, o))
        .collect();
    for (name, orig) in [
        ("dual_chacha_qr".to_string(), lowered(DUAL_CHACHA_QR)),
        ("crc_step".to_string(), crc_step_module()),
    ] {
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name} must be scheduled");
        out.push((name, orig, sched_mod));
    }
    out
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i64;
    for line in s.lines() {
        if line.trim_start().starts_with(';') {
            continue;
        }
        for ch in line.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

fn rewrite_val(e: &mut Expr, from: Value, to: Value) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => {
            if *v == from {
                *v = to;
            }
        }
        Expr::Bin(_, a, b) => {
            rewrite_val(a, from, to);
            rewrite_val(b, from, to);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => rewrite_val(a, from, to),
    }
}

/// Real dependency-breaking mutation: swap two adjacent `Instr::Update`s
/// (`idx` writes `dst0` from `src0`; `idx + 1` reads `dst0` in its operand `e`
/// — a RAW hazard) while rewiring `idx + 1`'s read from `dst0` to `src0` so
/// the mutated block stays well formed (`wf::check` passes) while violating
/// the true RAW dependence.
fn break_raw_dependence(orig: &Module, proc_idx: Option<usize>, idx: usize) -> Module {
    let mut bad = orig.clone();
    let proc = match proc_idx {
        Some(i) => &mut bad.procs[i],
        None => &mut bad.main,
    };
    let blk = Arc::make_mut(&mut proc.blocks[0]);
    let (src0, dst0) = match &blk.body[idx] {
        Instr::Update { src, dst, .. } => (*src, *dst),
        other => panic!("expected Update at {idx}, got {other:?}"),
    };
    if let Instr::Update { e, .. } = &mut blk.body[idx + 1] {
        assert!(
            e.reads(dst0),
            "expected RAW read of {dst0:?} at {}",
            idx + 1
        );
        rewrite_val(e, dst0, src0);
    } else {
        panic!("expected Update at {}", idx + 1);
    }
    blk.body.swap(idx, idx + 1);
    bad
}

fn cex_head_words(cex: &[(String, Val)], n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("h{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("h_i in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

/// Block `b` as `main` of a module with the store and procedure table of `m`:
/// entered at `begin` with its head values, left at `end` with its tail
/// values (a conditional tail's choice is a function of those words).
fn block_module(m: &Module, b: &Block) -> Module {
    Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            name: "pass3_block".to_string(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(b.head.values().to_vec()),
                body: b.body.clone(),
                tail: Link::Ends(b.tail.values().to_vec()),
            })],
        },
    }
}

/// The `QF_BV` certificate that block `y` (of `after`) equals block `x` (of
/// `before`) with every call inlined: from the same free words, both runs end
/// or stop alike, with the same stop code and, when they end, the same words.
fn inlined_cert(before: &Module, after: &Module, x: &Block, y: &Block, name: &str) -> Certificate {
    let (ma, mb) = (block_module(before, x), block_module(after, y));
    let ca = wf::check(&ma).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let cb = wf::check(&mb).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt pass3 inlined-call certificate: {name}\nclaim: from every store, the scheduled block (callees inlined) ends or stops as the original, with the same stop code and end words\nthe first check-sat must be sat, the second unsat"
    ));
    let words: Vec<String> = (0..before.vars.len())
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let ra = encode(&mut s, &ca, Target::Main, Dir::Forward, &words)
        .unwrap_or_else(|e| panic!("{name}: original: {e}"));
    let rb = encode(&mut s, &cb, Target::Main, Dir::Forward, &words)
        .unwrap_or_else(|e| panic!("{name}: scheduled: {e}"));
    let mut claims = vec![
        eq(&ra.ok, &rb.ok),
        app("=>", &[&not(&ra.ok), &eq(&ra.stop, &rb.stop)]),
    ];
    claims.extend(
        ra.store
            .iter()
            .zip(&rb.store)
            .map(|(a, b)| app("=>", &[&ra.ok, &eq(a, b)])),
    );
    let premises = s.clone();
    s.assert_named("pass3_differs", &not(&and(&claims)));
    Certificate {
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: format!(
            "{}(check-sat)\n(reset)\n{}(check-sat)\n",
            premises.text(),
            s.text()
        ),
        inputs: words,
        lemmas: Vec::new(),
        refine: None,
    }
}

fn has_call(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Call { .. }))
}

/// Pass 3 certificates of `after` against `before`, one per changed block:
/// the rewrite certificate for call-free blocks, the inlined-call
/// certificate for blocks that hold a call.
fn pass3_certs(before: &Module, after: &Module, name: &str) -> Vec<Certificate> {
    let mut plain = before.clone();
    let mut out = Vec::new();
    let procs = |m: &Module| m.procs.iter().chain([&m.main]).cloned().collect::<Vec<_>>();
    let (pa, pb) = (procs(before), procs(after));
    for (k, (p, q)) in pa.iter().zip(&pb).enumerate() {
        let mut chained = HashSet::new();
        for chain in guards::chains(p) {
            chained.extend(chain.members.iter().copied());
            if chain.members.iter().any(|&b| p.blocks[b] != q.blocks[b]) {
                let cname = format!("{name} {} chain b{}", p.name, chain.members[0]);
                out.extend(chain_certs(before, after, (p, q), &chain, &cname));
            }
        }
        for (bi, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if x == y || chained.contains(&bi) {
                continue;
            }
            if has_call(x) {
                let cname = format!("{name} {} b{bi} inlined", p.name);
                out.push(inlined_cert(before, after, x, y, &cname));
            } else {
                let target = match plain.procs.get_mut(k) {
                    Some(t) => t,
                    None => &mut plain.main,
                };
                target.blocks[bi] = y.clone();
            }
        }
    }
    if plain != *before {
        out.extend(certs(before, &plain, name));
    }
    out
}

/// The store slot of every value of `blocks` (one procedure's blocks):
/// heads by position, results by their source's slot.
fn slots_of<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> HashMap<Value, usize> {
    let mut slot = HashMap::new();
    for b in blocks {
        slot.extend(b.head.values().iter().enumerate().map(|(s, &v)| (v, s)));
        for i in &b.body {
            match i {
                Instr::Update { dst, src, .. }
                | Instr::Mem { dst, src, .. }
                | Instr::Flag { dst, src, .. } => {
                    let s = slot[src];
                    slot.insert(*dst, s);
                }
                Instr::Swap { dst, src } => {
                    let (a, c) = (slot[&src.0], slot[&src.1]);
                    slot.insert(dst.0, a);
                    slot.insert(dst.1, c);
                }
                Instr::Call { results, .. } => {
                    slot.extend(results.iter().enumerate().map(|(s, &v)| (v, s)));
                }
            }
        }
    }
    slot
}

/// The pieces of `chain` of `p` as standalone `main` block lists (entry
/// head as `begin`, exit tail as `end`, the arms of their diamonds last),
/// cut at every call when `cut` (a piece ends with the call's arguments and
/// the next begins with its results).
fn chain_pieces(p: &Proc, chain: &Chain, cut: bool) -> Vec<Vec<Block>> {
    let (mut out, mut cur, mut arms) = (Vec::new(), Vec::new(), Vec::new());
    let first = &p.blocks[chain.members[0]];
    let mut head = Link::Ends(first.head.values().to_vec());
    for (k, &bi) in chain.members.iter().enumerate() {
        let b = &p.blocks[bi];
        if k > 0 {
            arms.extend(chain.arms[k - 1].iter().map(|&a| (*p.blocks[a]).clone()));
            head = b.head.clone();
        }
        let mut body = Vec::new();
        for ins in &b.body {
            match ins {
                Instr::Call { args, results, .. } if cut => {
                    let h = std::mem::replace(&mut head, Link::Ends(results.clone()));
                    cur.push(Block {
                        head: h,
                        body: std::mem::take(&mut body),
                        tail: Link::Ends(args.clone()),
                    });
                    cur.append(&mut arms);
                    out.push(std::mem::take(&mut cur));
                }
                _ => body.push(ins.clone()),
            }
        }
        let tail = if k + 1 == chain.members.len() {
            Link::Ends(b.tail.values().to_vec())
        } else {
            b.tail.clone()
        };
        let h = std::mem::replace(&mut head, Link::Ends(Vec::new()));
        cur.push(Block {
            head: h,
            body,
            tail,
        });
    }
    cur.append(&mut arms);
    out.push(cur);
    out
}

/// Entry park flags of a piece: a slot whose first flag instruction is a
/// wake starts parked in that mode (`park::check` makes flags
/// path-independent); every other slot is live.
fn entry_parks(blocks: &[Block], vars: usize) -> Vec<String> {
    let slot = slots_of(blocks);
    let mut parks = vec![None; vars];
    let mut seen = vec![false; vars];
    for ins in blocks.iter().flat_map(|b| &b.body) {
        if let Instr::Flag { op, src, .. } = ins {
            let s = slot[src];
            if let (FlagOp::Wake { z }, false) = (op, seen[s]) {
                parks[s] = Some(*z);
            }
            seen[s] = true;
        }
    }
    parks.into_iter().map(machine::flag).collect()
}

/// The certificate that piece `y` (of `after`) equals piece `x` (of
/// `before`), callees inlined (see the module documentation).
fn piece_cert(
    (before, after): (&Module, &Module),
    (x, y): (&[Block], &[Block]),
    name: &str,
) -> Result<Certificate, EncodeError> {
    let module = |m: &Module, blocks: &[Block]| Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            name: "pass3_chain".to_string(),
            blocks: blocks.iter().cloned().map(Arc::new).collect(),
        },
    };
    let (ma, mb) = (module(before, x), module(after, y));
    let ca = wf::check(&ma).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let cb = wf::check(&mb).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let machine_run = x
        .iter()
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. } | Instr::Flag { .. }));
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt pass3 assertion-chain certificate: {name}\nclaim: from every store, the scheduled chain ends or stops as the original, with the same stop code and end state\nthe first check-sat must be sat, the second unsat"
    ));
    let n = before.vars.len();
    let words: Vec<String> = (0..n)
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = words.clone();
    let (ra, rb) = if machine_run {
        let size = s.declare("msize", Sort::Bv(32));
        let array = s.declare("m", Sort::Mem);
        inputs.push(size.clone());
        let start = Start {
            words: words.clone(),
            parks: entry_parks(x, n),
            mem: Mem { array, size },
        };
        (
            encode_machine(&mut s, &ca, Target::Main, Dir::Forward, &start)?,
            encode_machine(&mut s, &cb, Target::Main, Dir::Forward, &start)?,
        )
    } else {
        (
            encode(&mut s, &ca, Target::Main, Dir::Forward, &words)?,
            encode(&mut s, &cb, Target::Main, Dir::Forward, &words)?,
        )
    };
    let mut claims = vec![
        eq(&ra.ok, &rb.ok),
        app("=>", &[&not(&ra.ok), &eq(&ra.stop, &rb.stop)]),
    ];
    let ends = ra
        .store
        .iter()
        .zip(&rb.store)
        .chain(ra.parks.iter().zip(&rb.parks));
    claims.extend(ends.map(|(a, b)| app("=>", &[&ra.ok, &eq(a, b)])));
    if let (Some(a), Some(b)) = (&ra.mem, &rb.mem) {
        claims.push(app("=>", &[&ra.ok, &eq(a, b)]));
    }
    let premises = s.clone();
    s.assert_named("pass3_chain_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: format!(
            "{}(check-sat)\n(reset)\n{}(check-sat)\n",
            premises.text(),
            s.text()
        ),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The certificates of chain `chain` of `p` (in `before`) against its
/// schedule in `q` (in `after`): one for the whole chain with callees
/// inlined, or, when a callee holds a loop, one per piece cut at its calls.
fn chain_certs(
    before: &Module,
    after: &Module,
    (p, q): (&Proc, &Proc),
    chain: &Chain,
    name: &str,
) -> Vec<Certificate> {
    let try_cut = |cut: bool| -> Result<Vec<Certificate>, EncodeError> {
        let (xs, ys) = (chain_pieces(p, chain, cut), chain_pieces(q, chain, cut));
        assert_eq!(xs.len(), ys.len(), "{name}: same calls");
        let many = xs.len() > 1;
        xs.iter()
            .zip(&ys)
            .enumerate()
            .map(|(k, (x, y))| {
                let pname = if many {
                    format!("{name} piece {k}")
                } else {
                    name.to_string()
                };
                piece_cert((before, after), (x, y), &pname)
            })
            .collect()
    };
    match try_cut(false) {
        Ok(cs) => cs,
        Err(EncodeError::Loop { .. }) => try_cut(true).unwrap_or_else(|e| panic!("{name}: {e}")),
        Err(e) => panic!("{name}: {e}"),
    }
}

/// Two-lane ARX kernel with four pure `mix` calls and independent whitening
/// chains (Pass 3 slice 2, #909, end-to-end case).
const MULTI_CALL_ARX: &str = include_str!("../../../recant-opt/tests/fixtures/multi_call_arx.rc");

/// Every #44 stdlib kernel and the multi-call fixture with its Pass 3
/// schedule, and how many blocks changed.
fn scheduled_stdlib() -> Vec<(&'static str, Module, Module, usize)> {
    STDLIB
        .iter()
        .chain(&[("multi_call_arx", MULTI_CALL_ARX)])
        .map(|&(name, src)| {
            let orig = lowered(src);
            let (sched_mod, rep) = schedule(&orig);
            (name, orig, sched_mod, rep.blocks_changed)
        })
        .collect()
}

fn rename_expr_use(e: &mut Expr, from: Value, to: Value) {
    rewrite_val(e, from, to);
}

/// Every consumed or read use of `from` in `ins` becomes `to`.
fn rename_use(ins: &mut Instr, from: Value, to: Value) {
    let sw = |v: &mut Value| {
        if *v == from {
            *v = to;
        }
    };
    match ins {
        Instr::Update { src, e, .. } => {
            sw(src);
            rename_expr_use(e, from, to);
        }
        Instr::Mem { src, addr, .. } => {
            sw(src);
            rename_expr_use(addr, from, to);
        }
        Instr::Flag { src, .. } => sw(src),
        Instr::Swap { src, .. } => {
            sw(&mut src.0);
            sw(&mut src.1);
        }
        Instr::Call { args, .. } => args.iter_mut().for_each(sw),
    }
}

/// Real soundness mutation: hoist update `j` (which consumes the result of
/// the call at `call` for a slot that call WRITES) above the call, rewiring
/// SSA so the mutated block stays well formed: the update now consumes the
/// call's argument, the call consumes the update's result, and the
/// update's old consumer takes the call's result.
fn hoist_over_call(orig: &Module, proc: usize, call: usize, j: usize) -> Module {
    let mut bad = orig.clone();
    let blk = Arc::make_mut(&mut bad.procs[proc].blocks[0]);
    let (dst, src) = match &blk.body[j] {
        Instr::Update { dst, src, e, .. } => {
            assert!(matches!(e, Expr::Lit(_)), "operand reads no call result");
            (*dst, *src)
        }
        other => panic!("expected Update at {j}, got {other:?}"),
    };
    let Instr::Call { args, results, .. } = &mut blk.body[call] else {
        panic!("expected Call at {call}");
    };
    let s = results
        .iter()
        .position(|&r| r == src)
        .expect("update consumes a call result");
    let arg = std::mem::replace(&mut args[s], dst);
    if let Instr::Update { src: js, .. } = &mut blk.body[j] {
        *js = arg;
    }
    for ins in blk.body.iter_mut().skip(j + 1) {
        rename_use(ins, dst, src);
    }
    let moved = blk.body.remove(j);
    blk.body.insert(call, moved);
    bad
}

fn assert_valid_rewrite_certs(cs: &[Certificate]) {
    for c in cs {
        assert_eq!(c.claim, Claim::Rewrite, "{}", c.name);
        // A chain with memory or flag instructions declares the data memory.
        let abv = c.name.contains(" chain ") && c.query.starts_with("(set-logic QF_ABV)\n");
        assert!(
            abv || c.query.starts_with("(set-logic QF_BV)\n"),
            "{}",
            c.name
        );
        assert_eq!(c.query.matches("(check-sat)\n").count(), 2, "{}", c.name);
        assert!(balanced_parens(&c.query), "{}: unbalanced parens", c.name);
    }
}

/// Tier 1 (no Z3): representative real Pass 3 scheduled programs generate
/// well-formed, balanced `QF_BV` `Claim::Rewrite` certificates without
/// invoking Z3 or re-lifting the full `real_programs()` corpus in Tier 1.
#[test]
fn pass3_scheduled_real_programs_generate_valid_qf_bv_rewrite_certificates() {
    let mut total_certs = 0usize;
    for (name, orig) in [
        ("dual_chacha_qr", lowered(DUAL_CHACHA_QR)),
        ("crc_step", crc_step_module()),
        ("expressions", lowered(EXPRESSIONS)),
    ] {
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name} must be scheduled");
        let cs = certs(&orig, &sched_mod, &format!("{name} pass3"));
        assert!(!cs.is_empty(), "{name}: expected >=1 changed-block cert");
        assert_valid_rewrite_certs(&cs);
        total_certs += cs.len();
    }
    assert!(total_certs >= 3);
}

/// Tier 3 (live Z3): every changed block of every Pass 3 scheduled real
/// program proves exact `QF_BV` equivalence (`UNSAT`) against its original.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_pass3_scheduled_real_program_proves_equiv_in_z3() {
    let changed = scheduled_changed();
    assert!(
        changed.len() >= 3,
        "expected >=3 real programs changed by Pass 3, got {}",
        changed.len()
    );
    let all: Vec<Certificate> = recant_smt::cert_par::each(&changed, |(name, orig, sched_mod)| {
        pass3_certs(orig, sched_mod, &format!("{name} pass3"))
    })
    .into_iter()
    .flatten()
    .collect();
    assert_valid_rewrite_certs(&all);
    let proved = prove_all("pass3-sched", &all, &|_, _| String::new());
    assert_eq!(proved, all.len());
    println!(
        "pass3-sched Z3 PROVED: {} real programs, {} changed blocks",
        changed.len(),
        proved
    );
}

/// Tier 3 (live Z3): real dependency-breaking schedule mutations on
/// `chacha_quarter_round.rc` (`d ^= a` moved before `a += b`) and
/// `linear_layer.rc` (`x1 ^= x0 ^ x2` moved before `x2 rotl= 3`) are refuted
/// by Z3 with concrete counterexamples confirmed by the R-MIR interpreter.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn dependency_breaking_schedule_mutations_are_refuted_by_z3() {
    let solver = z3();

    // 1. ChaCha20 quarter round: break RAW on `a` between instr 0 (`a += b`) and 1 (`d ^= a`).
    let chacha_orig = lowered(CHACHA_QR);
    let chacha_bad = break_raw_dependence(&chacha_orig, None, 0);
    let cs1 = certs(&chacha_orig, &chacha_bad, "chacha-raw-break");
    assert_eq!(cs1.len(), 1);
    let v1 = cert::prove(&solver, &cs1[0]).expect("decided");
    let Outcome::Refuted(cex1) = v1.outcome else {
        panic!(
            "expected Refuted for ChaCha RAW break, got {:?}",
            v1.outcome
        );
    };
    let st1 = cex_head_words(&cex1, chacha_orig.vars.len());
    let (ca1, cb1) = (
        wf::check(&chacha_orig).expect("wf"),
        wf::check(&chacha_bad).expect("wf"),
    );
    assert_ne!(
        run(&ca1, Dir::Forward, 4, 0, &st1),
        run(&cb1, Dir::Forward, 4, 0, &st1),
        "interpreter confirms ChaCha RAW counterexample {st1:x?}"
    );

    // 2. Serpent linear layer (`lt`, proc 0): break RAW on `x2` between instr 1 (`x2 rotl= 3`)
    // and instr 2 (`x1 ^= x0 ^ x2`).
    let lin_orig = lowered(LINEAR_LAYER);
    let lin_bad = break_raw_dependence(&lin_orig, Some(0), 1);
    let cs2 = certs(&lin_orig, &lin_bad, "linear-layer-raw-break");
    assert_eq!(cs2.len(), 1);
    let v2 = cert::prove(&solver, &cs2[0]).expect("decided");
    let Outcome::Refuted(cex2) = v2.outcome else {
        panic!(
            "expected Refuted for linear_layer RAW break, got {:?}",
            v2.outcome
        );
    };
    let st2 = cex_head_words(&cex2, lin_orig.vars.len());
    let (ca2, cb2) = (
        wf::check(&lin_orig).expect("wf"),
        wf::check(&lin_bad).expect("wf"),
    );
    assert_ne!(
        run(&ca2, Dir::Forward, 4, 0, &st2),
        run(&cb2, Dir::Forward, 4, 0, &st2),
        "interpreter confirms linear_layer RAW counterexample {st2:x?}"
    );

    println!("pass3-sched Z3 REFUTED: chacha RAW cex={st1:x?}, linear_layer RAW cex={st2:x?}");
}

/// Changed blocks outside assertion-diamond chains, and changed chains, of
/// `after` against `before`.
fn changed_units(before: &Module, after: &Module) -> (usize, usize) {
    let (mut blocks, mut chains) = (0usize, 0usize);
    for (p, q) in before
        .procs
        .iter()
        .chain([&before.main])
        .zip(after.procs.iter().chain([&after.main]))
    {
        let mut chained = HashSet::new();
        for chain in guards::chains(p) {
            chained.extend(chain.members.iter().copied());
            chains += usize::from(chain.members.iter().any(|&b| p.blocks[b] != q.blocks[b]));
        }
        blocks += (0..p.blocks.len())
            .filter(|b| !chained.contains(b) && p.blocks[*b] != q.blocks[*b])
            .count();
    }
    (blocks, chains)
}

/// Tier 1 (no Z3): every Pass 3 scheduled #44 stdlib kernel generates
/// well-formed `QF_BV` certificates for each changed block (inlined-call for
/// `siphash_round`'s `sip_round`, whose updates move across `arx_add` calls)
/// and each changed assertion-diamond chain (`QF_ABV` with memory).
#[test]
fn pass3_scheduled_stdlib_kernels_generate_valid_qf_bv_certificates() {
    let mut total = 0usize;
    for (name, orig, sched_mod, changed) in scheduled_stdlib() {
        let cs = pass3_certs(&orig, &sched_mod, &format!("{name} pass3"));
        let (blocks, chains) = changed_units(&orig, &sched_mod);
        let chain_certs = cs.iter().filter(|c| c.name.contains(" chain ")).count();
        assert_eq!(
            cs.len() - chain_certs,
            blocks,
            "{name}: one per changed block"
        );
        assert!(
            chain_certs >= chains && (chains == 0) == (chain_certs == 0),
            "{name}"
        );
        assert_eq!(
            blocks + chains == 0,
            changed == 0,
            "{name}: changed blocks covered"
        );
        println!(
            "pass3-sched {name}: {changed} changed blocks -> {blocks} block certificates, \
             {chains} chains -> {chain_certs} chain certificates"
        );
        assert_valid_rewrite_certs(&cs);
        if name == "multi_call_arx" {
            assert_eq!(cs.len(), 1);
            assert!(cs[0].name.ends_with("main b0 inlined"), "{}", cs[0].name);
        }
        total += cs.len();
    }
    assert!(
        total >= 2,
        "expected siphash_round and multi_call_arx blocks"
    );
}

/// Tier 3 (live Z3): every changed block of every Pass 3 scheduled #44 stdlib
/// kernel proves exact `QF_BV` equivalence (`UNSAT`) with callees inlined.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_pass3_scheduled_stdlib_kernel_proves_equiv_in_z3() {
    let all: Vec<Certificate> = scheduled_stdlib()
        .iter()
        .flat_map(|(name, orig, sched_mod, _)| {
            pass3_certs(orig, sched_mod, &format!("{name} pass3"))
        })
        .collect();
    assert!(!all.is_empty());
    assert_valid_rewrite_certs(&all);
    assert!(all.iter().any(|c| c.name.starts_with("multi_call_arx")));
    let proved = prove_all("pass3-sched-stdlib", &all, &|_, _| String::new());
    assert_eq!(proved, all.len());
    println!("pass3-sched-stdlib Z3 PROVED: {proved} changed blocks");
}

/// Tier 3 (live Z3): hoisting `st.v0 rotl= 16` above `call arx_add(st.v0,
/// st.v1)`, which WRITES `st.v0`, in `siphash_round.rc`'s `sip_round` is a WAW
/// violation the exact-footprint DAG rejects, and Z3 refutes it with a
/// counterexample the R-MIR interpreter confirms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn moving_an_update_across_a_call_that_writes_its_slot_is_refuted_by_z3() {
    let sip = lowered(STDLIB[1].1);
    let round = 4usize;
    let blk = &sip.procs[round].blocks[0];
    assert_eq!(sip.procs[round].name, "sip_round__st");

    // The scheduler's DAG rejects this order (WAW on `st.v0` across the call).
    let dag = Dag::build(blk, &Footprints::of(&sip));
    let mut order: Vec<usize> = (0..blk.body.len()).collect();
    order.remove(3);
    order.insert(0, 3);
    let err = dag.verify_order(&order).expect_err("WAW across call");
    assert_eq!(err.kind, Some(HazardKind::Waw));

    let bad = hoist_over_call(&sip, round, 0, 3);
    let cb = wf::check(&bad).expect("mutated module stays well formed");
    let ca = wf::check(&sip).expect("wf");
    let c = inlined_cert(
        &sip,
        &bad,
        blk,
        &bad.procs[round].blocks[0],
        "sip_round call-waw-break",
    );
    assert!(c.query.starts_with("(set-logic QF_BV)\n"));
    let v = cert::prove(&z3(), &c).expect("decided");
    let Outcome::Refuted(cex) = v.outcome else {
        panic!(
            "expected Refuted for the call WAW break, got {:?}",
            v.outcome
        );
    };
    let st = cex_head_words(&cex, sip.vars.len());
    let (ra, rb) = (
        run(&ca, Dir::Forward, 8, 8, &st),
        run(&cb, Dir::Forward, 8, 8, &st),
    );
    assert_ne!(
        ra, rb,
        "interpreter confirms call WAW counterexample {st:x?}"
    );
    let (mba, mbb) = (
        block_module(&sip, blk),
        block_module(&bad, &bad.procs[round].blocks[0]),
    );
    let (ba, bb) = (wf::check(&mba).expect("wf"), wf::check(&mbb).expect("wf"));
    assert_ne!(
        run(&ba, Dir::Forward, 4, 0, &st),
        run(&bb, Dir::Forward, 4, 0, &st),
        "the block alone differs on {st:x?}"
    );
    println!("pass3-sched Z3 REFUTED: sip_round call WAW cex={st:x?}");
}

/// Real soundness mutation (Pass 3 slice 3, #920): sink the last update of
/// chain member `a` of `main` below the exit assertion heading member `j`,
/// rewiring SSA so the module stays well formed: `a`'s `if 1` tail passes
/// the update's source, and the update now consumes `j`'s head value and
/// feeds every later use in `j`.
fn sink_across_guard(orig: &Module, a: usize, j: usize) -> Module {
    let mut bad = orig.clone();
    let blk = Arc::make_mut(&mut bad.main.blocks[a]);
    let Some(Instr::Update { op, dst, src, e }) = blk.body.pop() else {
        panic!("expected an update ending block {a}");
    };
    let Link::Fork(f) = &mut blk.tail else {
        panic!("expected the `if 1` tail of block {a}");
    };
    let s = f.values.iter().position(|&v| v == dst).expect("passed on");
    f.values[s] = src;
    let jb = Arc::make_mut(&mut bad.main.blocks[j]);
    let h = jb.head.values()[s];
    for ins in &mut jb.body {
        rename_use(ins, h, dst);
    }
    match &mut jb.tail {
        Link::Ends(vs) | Link::Jump(_, vs) => {
            vs.iter_mut().filter(|v| **v == h).for_each(|v| *v = dst)
        }
        Link::Fork(f) => {
            rewrite_val(&mut f.cond, h, dst);
            f.values
                .iter_mut()
                .filter(|v| **v == h)
                .for_each(|v| *v = dst);
        }
    }
    jb.body.insert(0, Instr::Update { op, dst, src: h, e });
    bad
}

/// Tier 3 (live Z3): sinking `i ^= LAST_BYTE` below the `delocal i = 0`
/// assertion `i == 0` in `crc32_byte.rc`'s `main` (a write of the guarded
/// variable moved across its assertion-only diamond) is a RAW violation the
/// guarded superblock DAG refuses, and Z3 refutes the chain certificate
/// with a counterexample the R-MIR interpreter confirms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn moving_a_guarded_write_across_its_assertion_is_refused_and_refuted_by_z3() {
    let crc = lowered(STDLIB[0].1);
    let calls = Footprints::of(&crc);
    let tail = guards::chains(&crc.main)
        .into_iter()
        .find(|c| {
            matches!(
                crc.main.blocks[*c.members.last().expect("members")].tail,
                Link::Ends(_)
            )
        })
        .expect("end chain");
    let (a, j) = (tail.members[0], tail.members[1]);

    // The scheduler's DAG refuses this order (RAW on `i` into the guard).
    let dag = guards::dag(&crc.main, &tail, &calls);
    assert!(dag.nodes[1].is_guard);
    let err = dag
        .verify_order(&[1, 0, 2])
        .expect_err("RAW into the guard");
    assert_eq!(
        (err.earlier, err.later, err.kind),
        (0, 1, Some(HazardKind::Raw))
    );

    let bad = sink_across_guard(&crc, a, j);
    let cb = wf::check(&bad).expect("mutated module stays well formed");
    let ca = wf::check(&crc).expect("wf");
    let cs = chain_certs(
        &crc,
        &bad,
        (&crc.main, &bad.main),
        &tail,
        "crc32 guard-raw-break",
    );
    assert_eq!(cs.len(), 1);
    assert!(cs[0].query.starts_with("(set-logic QF_BV)\n"));
    let v = cert::prove(&z3(), &cs[0]).expect("decided");
    let Outcome::Refuted(cex) = v.outcome else {
        panic!(
            "expected Refuted for the guard RAW break, got {:?}",
            v.outcome
        );
    };
    let st = cex_head_words(&cex, crc.vars.len());
    let chain_main = |m: &Module, p: &Proc| Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            name: "pass3_chain".to_string(),
            blocks: chain_pieces(p, &tail, false)
                .remove(0)
                .into_iter()
                .map(Arc::new)
                .collect(),
        },
    };
    let (ma, mb) = (chain_main(&crc, &crc.main), chain_main(&bad, &bad.main));
    let (ra, rb) = (
        run(&wf::check(&ma).expect("wf"), Dir::Forward, 4, 0, &st),
        run(&wf::check(&mb).expect("wf"), Dir::Forward, 4, 0, &st),
    );
    assert_ne!(
        ra, rb,
        "interpreter confirms guard RAW counterexample {st:x?}"
    );
    // The whole program differs too: the real loop leaves `i` = 3, so the
    // mutated `delocal i = 0` assertion always fails.
    let start = vec![0, 0, 0, 0, 0, 0, 49, 50, 51, 52];
    let (wa, wb) = (
        run(&ca, Dir::Forward, 16, 16, &start),
        run(&cb, Dir::Forward, 16, 16, &start),
    );
    assert!(wa.is_ok(), "original runs: {wa:?}");
    assert_eq!(wb, Err(recant_mir::interp::Stop::Assert), "mutated stops");
    println!(
        "pass3-sched Z3 REFUTED in {:.3} s: crc32 guard RAW cex={st:x?} ({ra:?} vs {rb:?})",
        v.secs
    );
}
