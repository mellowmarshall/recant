//! The one-bit forms of the linear reading (`recant_opt::onebit`) against
//! R-MIR's own evaluator, and the linear pass under an entry contract
//! (`recant_opt::pass::optimize_under`, issue #336) on one CRC step in the
//! form the lifter writes it (compute, copy out, uncompute; the select
//! `y ^ b * (x ^ y)`, the bit tests, the signed byte test).

use recant_mir::eval::eval;
use recant_mir::interp::run;
use recant_mir::ir::{BinOp, Dir, Expr, ShiftOp, Value};
use recant_mir::wf;
use recant_opt::gf2::Bits;
use recant_opt::linear::{self, Form};
use recant_opt::pass::{self, Method, Place};
use recant_opt::sample;

fn v(i: u32) -> Expr {
    Expr::Val(Value(i))
}
fn lit(k: u32) -> Expr {
    Expr::Lit(k)
}
fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}
fn not(a: Expr) -> Expr {
    Expr::Not(Box::new(a))
}
fn shr(a: Expr, k: u32) -> Expr {
    Expr::Shift(ShiftOp::Right, Box::new(a), k)
}

/// The reflected CRC-32 polynomial (`recant-workloads`' `crc32::POLY`).
const POLY: u32 = 0xEDB8_8320;

/// Two input words, `%0` and `%1`.
const N: usize = 64;

/// The word of `f` when the inputs are `x`.
fn word(f: &Form, x: &[u32; 2]) -> u32 {
    let mut b = Bits::zero(N);
    b.set_word(0, x[0]);
    b.set_word(1, x[1]);
    (0..32).fold(f.k, |w, r| w ^ u32::from(f.rows[r].dot(&b)) << r)
}

/// Edge words and splitmix64 words.
pub(crate) fn samples() -> Vec<[u32; 2]> {
    let mut out = vec![[0, 0], [u32::MAX, u32::MAX], [1, 0x8000_0000], [0x80, 0x7f]];
    let mut s: u64 = 11;
    for _ in 0..64 {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (s ^ (s >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        out.push([z as u32, (z >> 32) as u32]);
    }
    out
}

/// The reading of `e` with the one-bit forms, checked against the
/// evaluator on every sampled word where it is taken (the forms are exact
/// on every word, not only under a contract).
fn read(e: &Expr) -> Option<Form> {
    let f = linear::expr_under(e, N, &|v: Value| Form::input(N, v.0 as usize), true)?;
    for x in samples() {
        let want = eval(e, &|v: Value| Some(x[v.0 as usize])).expect("evaluates");
        assert_eq!(word(&f, &x), want, "{e:?} at {x:x?}");
    }
    Some(f)
}

#[test]
fn the_lifted_forms_of_a_bit_times_a_word_are_read_exactly() {
    let b = || bin(BinOp::And, v(0), lit(1));
    let forms = [
        // the select `b ? x : y` as the lifter writes it, `x ^ y` = POLY
        bin(BinOp::Mul, b(), bin(BinOp::Xor, lit(POLY ^ 7), lit(7))),
        bin(BinOp::Mul, lit(POLY), b()),
        // bit tests, before and after the e-graph's `!(e == 0)` to `!!e`
        not(bin(BinOp::Eq, bin(BinOp::And, v(0), lit(4)), lit(0))),
        not(not(bin(BinOp::And, v(0), lit(4)))),
        bin(BinOp::Eq, bin(BinOp::And, v(1), lit(0x100)), lit(0x100)),
        // a mask of a bit, and the sign extension of bit 31
        bin(BinOp::And, bin(BinOp::Sub, lit(0), b()), lit(POLY)),
        bin(BinOp::Sub, lit(0), shr(v(1), 31)),
        // `e < 2^j` as `(e >> j) == 0`: the signed test of a byte
        bin(
            BinOp::Lt,
            bin(BinOp::Xor, bin(BinOp::And, v(0), lit(0xff)), lit(128)),
            bin(BinOp::Xor, lit(0), lit(128)),
        ),
        // two words on the same bit
        bin(BinOp::Add, b(), bin(BinOp::Mul, b(), lit(3))),
    ];
    for e in &forms {
        let f = read(e).unwrap_or_else(|| panic!("{e:?} is refused"));
        assert!(!f.is_constant(), "{e:?}");
        // without the one-bit forms (every entry), none is read
        let plain = linear::expr(e, N, &|v: Value| Form::input(N, v.0 as usize));
        assert!(plain.is_none(), "{e:?} read without the one-bit forms");
    }
}

#[test]
fn words_on_more_than_one_bit_are_refused() {
    let refused = [
        // two bits times a constant: carries
        bin(BinOp::Mul, bin(BinOp::And, v(0), lit(3)), lit(5)),
        // a bit times a word: a product of inputs
        bin(BinOp::Mul, bin(BinOp::And, v(0), lit(1)), v(1)),
        // two different bits
        bin(BinOp::Mul, bin(BinOp::And, v(0), lit(1)), shr(v(1), 31)),
        bin(BinOp::Eq, bin(BinOp::And, v(0), lit(3)), lit(0)),
        not(bin(BinOp::And, v(0), lit(6))),
        // `e < 2^j` with more than one bit of `e >> j`
        bin(BinOp::Lt, v(0), lit(128)),
        // `e < k` with `k` not a power of two, `e` on two bits
        bin(BinOp::Lt, bin(BinOp::And, v(0), lit(0x300)), lit(0x101)),
        // ... where `e >> ctz(10)` = `e >> 1` is one input bit (bit 31) and
        // a constant: `e < 10` is 1 when bit 31 is 0, and `(e >> 1) == 0`
        // never is
        bin(
            BinOp::Lt,
            bin(BinOp::Xor, bin(BinOp::And, v(0), lit(0x8000_0001)), lit(8)),
            lit(10),
        ),
    ];
    for e in &refused {
        assert!(read(e).is_none(), "{e:?} is read");
    }
}

/// One step of the lifted CRC-32 byte update (`kernels::crc32_byte`'s
/// first bit, its copy out and its uncompute, as the lifter prints it),
/// and the byte's signed test of its last bit copied out too.
pub(crate) const STEP: &str = "vars crc byte out t0 t1 t2 t3 t4 t5 t6
proc main
begin(%0, %1, %2, %3, %4, %5, %6, %7, %8, %9)
  %10 := %3 ^= (%1 & 1)
  %11 := %4 ^= (%0 >> 1)
  %12 := %5 ^= (%0 & 1)
  %13 := %6 ^= (%12 ^ %10)
  %14 := %7 ^= (%11 ^ 3988292384)
  %15 := %8 ^= (%11 ^ (%13 * (%14 ^ %11)))
  %16 := %9 ^= ((%1 ^ 128) < (0 ^ 128))
  %17 := %2 ^= (%15 ^ %16)
  %18 := %16 ^= ((%1 ^ 128) < (0 ^ 128))
  %19 := %15 ^= (%11 ^ (%13 * (%14 ^ %11)))
  %20 := %14 ^= (%11 ^ 3988292384)
  %21 := %13 ^= (%12 ^ %10)
  %22 := %12 ^= (%0 & 1)
  %23 := %11 ^= (%0 >> 1)
  %24 := %10 ^= (%1 & 1)
  end(%0, %1, %17, %24, %23, %22, %21, %20, %19, %18)
";

/// The lifter's contract for [`STEP`]: `byte` below 256, every variable
/// but the inputs 0.
pub(crate) fn contract() -> Vec<u32> {
    let mut zero = vec![u32::MAX; 10];
    zero[0] = 0;
    zero[1] = !0xff;
    zero
}

/// The CRC step's `out`, from `crc` and `byte` (`recant-workloads`'
/// `crc32::step`), with the byte's bit 7 added in.
pub(crate) fn want(crc: u32, byte: u32) -> u32 {
    let shifted = crc >> 1;
    let step = if (crc & 1 == 1) != (byte & 1 == 1) {
        shifted ^ POLY
    } else {
        shifted
    };
    step ^ (byte >> 7 & 1)
}

#[test]
fn the_lifted_crc_step_is_one_region_under_the_contract() {
    let m = recant_mir::parse::parse(STEP).expect("parses");
    let body = m.main.blocks[0].body.len();
    // from every entry, the select and the compares end regions
    assert!(pass::regions(&m, Place::Main).len() > 1);
    let rs = pass::regions_under(&m, Place::Main, &contract());
    assert_eq!(rs.len(), 1, "{} regions", rs.len());
    let r = &rs[0];
    assert_eq!((r.start, r.end), (0, body));
    // `out` is the one slot that changes: written once
    let cs = pass::candidates(&m, Place::Main, r);
    let by_slots = cs.iter().find(|c| c.method == Method::Slots);
    let c = by_slots.expect("a candidate by slots");
    assert_eq!(c.code.len(), 1, "{:?}", c.code);
    let old = &m.main.blocks[0].body[..];
    assert!(sample::agrees_under(
        &r.inputs, &r.outputs, old, &c.code, &c.ends, &r.zero
    ));
    let (a, b) = (
        wf::check(&m).expect("wf"),
        wf::check(&c.module).expect("wf"),
    );
    for [crc, w] in samples() {
        let mut start = vec![0; 10];
        (start[0], start[1]) = (crc, w & 0xff);
        let (x, y) = (
            run(&a, Dir::Forward, 1, 0, &start),
            run(&b, Dir::Forward, 1, 0, &start),
        );
        assert_eq!(x, y, "crc {crc:#x} byte {:#x}", w & 0xff);
        let end = y.expect("runs");
        assert_eq!(end[2], want(crc, w & 0xff), "crc {crc:#x}");
        assert_eq!(&end[3..], &[0; 7], "the ancillas end 0");
    }
    // off the contract (an ancilla not 0), the candidate is wrong: it is
    // right under the contract only
    let mut start = vec![0; 10];
    (start[0], start[5]) = (2, 1);
    let off = (
        run(&a, Dir::Forward, 1, 0, &start),
        run(&b, Dir::Forward, 1, 0, &start),
    );
    assert_ne!(off.0, off.1);
    // by slots, one bit step is dearer than as lifted; in the step form
    // (#338: rotate, then the masked step through a clean ancilla) it is
    // cheaper (73 -> 26 PISA-T), and kept; the program runs as the original
    // under the contract
    let (o, log) = pass::optimize_under(&m, &contract());
    type Kept = (bool, Option<Method>, Option<usize>, Option<usize>);
    let kept: Vec<Kept> = log
        .iter()
        .map(|r| {
            let best = r.best.map(|b| b.0);
            (
                r.accepted,
                best,
                r.before.pisa,
                r.best.and_then(|b| b.1.pisa),
            )
        })
        .collect();
    assert!(
        matches!(kept[..], [(true, Some(Method::Serial), Some(65), Some(24))]),
        "{kept:?}"
    );
    let o = wf::check(&o).expect("wf");
    for [crc, w] in samples() {
        let mut start = vec![0; 10];
        (start[0], start[1]) = (crc, w & 0xff);
        let end = run(&o, Dir::Forward, 1, 0, &start).expect("runs");
        assert_eq!(end[2], want(crc, w & 0xff), "crc {crc:#x}");
        assert_eq!(&end[3..], &[0; 7], "the ancillas end 0");
    }
}

/// `src` optimized under `zero` runs as `src` from each of `starts` (which
/// meet the contract).
fn same_under(src: &str, zero: &[u32], starts: &[Vec<u32>]) {
    let m = recant_mir::parse::parse(src).expect("parses");
    let (o, _) = pass::optimize_under(&m, zero);
    let (a, b) = (wf::check(&m).expect("wf"), wf::check(&o).expect("wf"));
    for st in starts {
        let (x, y) = (
            run(&a, Dir::Forward, 1, 0, st),
            run(&b, Dir::Forward, 1, 0, st),
        );
        assert_eq!(x, y, "start {st:?}\n{}", recant_mir::print::print(&o));
    }
}

/// `a` is written (`a += 5`, not linear) before the region that reads
/// `(a & 1) * 7`: `a` is no longer its head value there, so the contract
/// says nothing of it, and the product is not read.
#[test]
fn a_slot_written_before_a_region_keeps_no_contract() {
    let src = "vars a b\nproc main\nbegin(%0, %1)\n  %2 := %0 += 5\n  %3 := %1 ^= ((%2 & 1) * 7)\n  end(%2, %3)\n";
    same_under(src, &[u32::MAX, u32::MAX], &[vec![0, 0]]);
}

/// The same in a block entered from a label: the contract is about the
/// procedure's start, so it holds in the entry block (a `begin` head)
/// only.
#[test]
fn a_block_entered_from_a_label_keeps_no_contract() {
    let src = "vars a b\nproc main\nbegin(%0, %1)\n  %2 := %0 += 5\n  -> L0(%2, %1)\nL0(%3, %4) <-\n  %5 := %4 ^= ((%3 & 1) * 7)\n  end(%3, %5)\n";
    same_under(src, &[u32::MAX, u32::MAX], &[vec![0, 0]]);
}
