//! The step form (`recant_opt::serial`, issue #338): crc32's byte map
//! factored exactly, steps that break the form's rules refused by the
//! exact check, and the form in the pass under an entry contract, on a
//! region that is not at its block's start, next to a second region that
//! keeps no contract, and refused where its masks differ.

use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_opt::gf2::{Affine, Bits, Mat, Mat32, compose32, identity32};
use recant_opt::pass::{self, Method, Place};
use recant_opt::serial::{self, Factor};
use recant_opt::synth::{Mask, Step};
use recant_workloads::crc32::{POLY, step, update_byte};

/// The word map of `f`, linear on its word: column `j` is `f(1 << j)`.
fn word_map(f: impl Fn(u32) -> u32) -> Mat32 {
    let cols: Vec<u32> = (0..32).map(|j| f(1 << j)).collect();
    std::array::from_fn(|r| (0..32).fold(0, |row, j| row | (cols[j] >> r & 1) << j))
}

/// The byte update's map on the register (`recant-workloads`' crc32, the
/// byte 0).
fn crc_byte() -> Mat32 {
    word_map(|c| update_byte(c, 0))
}

#[test]
fn the_crc_byte_map_is_eight_masked_steps_with_the_polynomial() {
    let t = crc_byte();
    let f = serial::factor(&t).expect("a factor");
    assert_eq!(
        f,
        Factor {
            n: 8,
            r: 31,
            k: POLY & !(1 << 31),
            q: 0
        }
    );
    // exact on the whole map: T, and T⁻¹ T the identity
    assert_eq!(f.map(), t);
    assert_eq!(compose32(&f.inverse(), &t), identity32());
    // one bit step is one masked step
    let one = serial::factor(&word_map(|c| step(c, false))).expect("a factor");
    assert_eq!((one.n, one.r, one.k, one.q), (1, 31, POLY & !(1 << 31), 0));
}

#[test]
fn maps_outside_the_form_have_no_factor() {
    // a rotation needs no masked step; the identity neither
    assert_eq!(serial::factor(&identity32()), None);
    // a step of crc32 then a step of CRC-32C (another mask): two masks
    let c = 0x82F6_3B78u32;
    let mixed = word_map(|x| {
        let s = step(x, false);
        (s >> 1) ^ if s & 1 == 1 { c } else { 0 }
    });
    assert_eq!(serial::factor(&mixed), None);
}

/// The map on slots `x` (live), `t` and `h` (clean) where `x' = T x`.
fn on_three(t: &Mat32) -> (Affine, Vec<u32>) {
    let n = 96;
    let mut rows = Vec::new();
    for s in 0..3 {
        for (r, word) in t.iter().enumerate() {
            let mut row = Bits::zero(n);
            match s {
                0 => row.set_word(0, *word),
                _ => row.flip(32 * s + r),
            }
            rows.push(row);
        }
    }
    let map = Affine {
        m: Mat { rows },
        c: Bits::zero(n),
    };
    (map, vec![0, u32::MAX, u32::MAX])
}

/// The steps of `T = (X_k R_r)^n` on slot 0, through slot 1, the mask
/// held in slot 2 (loaded with `load`, unloaded with `unload`) when it
/// is [`Mask::Slot`].
fn by_hand(n: usize, r: u32, mask: Mask, temp: usize, load: u32, unload: u32) -> Vec<Step> {
    let xor = |slot, k| Step::Xor {
        slot,
        terms: Vec::new(),
        k,
    };
    let held = matches!(mask, Mask::Slot(_));
    let mut out: Vec<Step> = held.then(|| xor(2, load)).into_iter().collect();
    for _ in 0..n {
        out.push(Step::Rot { slot: 0, k: r });
        out.push(Step::Masked {
            slot: 0,
            temp,
            mask,
        });
    }
    out.extend(held.then(|| xor(2, unload)));
    out
}

#[test]
fn steps_that_break_the_form_are_refused_exactly() {
    let k = POLY & !(1 << 31);
    let (map, zero) = on_three(&crc_byte());
    let ok = |s: &[Step]| serial::agrees(s, &map, &zero);
    assert!(ok(&by_hand(8, 31, Mask::Slot(2), 1, k, k)));
    assert!(ok(&by_hand(8, 31, Mask::Lit(k), 1, 0, 0)));
    // the found steps are those
    let found = serial::steps(&map, &zero, &recant_opt::cost::estimate);
    assert_eq!(
        found,
        vec![
            by_hand(8, 31, Mask::Slot(2), 1, k, k),
            by_hand(8, 31, Mask::Lit(k), 1, 0, 0)
        ]
    );
    // a mask that sets the control bit: bit 31 changes and `t` is left 1
    assert!(!ok(&by_hand(8, 31, Mask::Lit(POLY), 1, 0, 0)));
    // one step fewer, one more, another rotation
    assert!(!ok(&by_hand(7, 31, Mask::Lit(k), 1, 0, 0)));
    assert!(!ok(&by_hand(9, 31, Mask::Lit(k), 1, 0, 0)));
    assert!(!ok(&by_hand(8, 1, Mask::Lit(k), 1, 0, 0)));
    // the held mask unloaded with another value
    assert!(!ok(&by_hand(8, 31, Mask::Slot(2), 1, k, k ^ 1)));
    // the control bit through a slot the contract does not make 0
    let live = vec![0, 0, u32::MAX];
    assert!(!serial::agrees(
        &by_hand(8, 31, Mask::Lit(k), 1, 0, 0),
        &map,
        &live
    ));
    // with no clean slot, the form gives nothing
    assert!(serial::steps(&map, &[0, 0, 0], &recant_opt::cost::estimate).is_empty());
}

/// Two crc32 bit steps into `out` (through `u`, uncomputed), each select
/// `(0 - t) & POLY` through the clean `t`, as one region that starts
/// after `a += 5`; `a += 1` ends it. After it, one more bit step into
/// `out` through `t`: `t` is 0 again there, but no longer its head value,
/// so the contract says nothing of it. `{P2}` is the second step's
/// polynomial.
pub(crate) const TWO: &str = "vars crc out t u a
proc main
begin(%0, %1, %2, %3, %4)
  %5 := %4 += 5
  %6 := %2 ^= (%0 & 1)
  %7 := %3 ^= ((%0 >> 1) ^ ((0 - %6) & 3988292384))
  %8 := %6 ^= (%0 & 1)
  %9 := %8 ^= (%7 & 1)
  %10 := %1 ^= ((%7 >> 1) ^ ((0 - %9) & {P2}))
  %11 := %9 ^= (%7 & 1)
  %12 := %11 ^= (%0 & 1)
  %13 := %7 ^= ((%0 >> 1) ^ ((0 - %12) & 3988292384))
  %14 := %12 ^= (%0 & 1)
  %15 := %5 += 1
  %16 := %14 ^= (%0 & 1)
  %17 := %10 ^= ((%0 >> 1) ^ ((0 - %16) & 3988292384))
  %18 := %16 ^= (%0 & 1)
  end(%0, %17, %18, %13, %15)
";

/// `crc`, `a` and every other variable 0: the contract of [`TWO`].
pub(crate) const ZERO: [u32; 5] = [0, u32::MAX, u32::MAX, u32::MAX, 0];

fn samples() -> Vec<(u32, u32)> {
    let mut out = vec![(0, 0), (u32::MAX, 7), (1, u32::MAX), (0x8000_0000, 1)];
    let mut s: u64 = 5;
    for _ in 0..48 {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (s ^ (s >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        out.push((z as u32, (z >> 32) as u32));
    }
    out
}

#[test]
fn a_region_after_the_block_start_takes_the_form_and_a_later_one_keeps_no_contract() {
    let src = TWO.replace("{P2}", &POLY.to_string());
    let m = recant_mir::parse::parse(&src).expect("parses");
    let rs = pass::regions_under(&m, Place::Main, &ZERO);
    // the first starts with its slots at their head values; after `a += 1`,
    // `t` and `out` were written, so neither keeps the contract's zero bits:
    // `(0 - t) & POLY` is not read, and it ends a region
    let spans: Vec<_> = rs.iter().map(|r| (r.start, r.end)).collect();
    assert_eq!(spans, [(1, 10), (11, 12), (13, 14)]);
    let t = |r: &recant_opt::region::Region| r.slots.iter().position(|s| *s == 2);
    for r in &rs[1..] {
        let at = t(r).expect("reads t");
        assert_eq!(r.zero[at], 0, "{r:?}");
        let cs = pass::candidates(&m, Place::Main, r);
        assert!(cs.iter().all(|c| c.method != Method::Serial));
    }
    let cs = pass::candidates(&m, Place::Main, &rs[0]);
    assert!(cs.iter().any(|c| c.method == Method::Serial));
    let (o, log) = pass::optimize_under(&m, &ZERO);
    let kept: Vec<_> = log.iter().filter(|r| r.accepted).collect();
    assert!(
        kept.iter()
            .any(|r| r.region.start == 1 && r.best.unwrap().0 == Method::Serial),
        "{log:?}"
    );
    let (a, b) = (wf::check(&m).expect("wf"), wf::check(&o).expect("wf"));
    for (crc, w) in samples() {
        let start = [crc, 0, 0, 0, w];
        let (x, y) = (
            run(&a, Dir::Forward, 1, 0, &start),
            run(&b, Dir::Forward, 1, 0, &start),
        );
        assert_eq!(x, y, "crc {crc:#x}\n{}", recant_mir::print::print(&o));
        let end = y.expect("runs");
        let want = step(step(crc, false), false) ^ step(crc, false);
        assert_eq!(end, vec![crc, want, 0, 0, w.wrapping_add(6)]);
    }
}

/// One crc32 bit step into `out` of `crc` turned left by 5 (turned back
/// after): `T` is the step after a rotation, `(X_k R_31) R_5`, so the
/// form starts with a rotation by `5 + 31`.
const TURNED: &str = "vars crc out t
proc main
begin(%0, %1, %2)
  %3 := %0 rotl= 5
  %4 := %2 ^= (%3 & 1)
  %5 := %1 ^= ((%3 >> 1) ^ ((0 - %4) & 3988292384))
  %6 := %4 ^= (%3 & 1)
  %7 := %3 rotr= 5
  end(%7, %5, %6)
";

#[test]
fn a_leading_rotation_is_part_of_the_form() {
    let turned = word_map(|c| step(c.rotate_left(5), false));
    let f = serial::factor(&turned).expect("a factor");
    assert_eq!((f.n, f.r, f.k, f.q), (1, 31, POLY & !(1 << 31), 5));
    assert_eq!(f.map(), turned);
    let m = recant_mir::parse::parse(TURNED).expect("parses");
    let zero = [0, u32::MAX, u32::MAX];
    let rs = pass::regions_under(&m, Place::Main, &zero);
    assert_eq!(rs.len(), 1);
    let cs = pass::candidates(&m, Place::Main, &rs[0]);
    assert!(cs.iter().any(|c| c.method == Method::Serial));
    let (o, log) = pass::optimize_under(&m, &zero);
    assert!(
        matches!(log[..], [ref r] if r.accepted && r.best.unwrap().0 == Method::Serial),
        "{log:?}"
    );
    let o = wf::check(&o).expect("wf");
    for (crc, _) in samples() {
        let end = run(&o, Dir::Forward, 1, 0, &[crc, 0, 0]).expect("runs");
        assert_eq!(end, vec![crc, step(crc.rotate_left(5), false), 0]);
    }
}

#[test]
fn a_clean_slot_that_gets_a_constant_is_changed() {
    let (mut map, zero) = on_three(&crc_byte());
    assert_eq!(serial::changed(&map, &zero), [0]);
    // slot 2 (0 at the start) ends 7: it changes, so it is not clean, and
    // two changed slots are not the form
    map.c.set_word(2, 7);
    assert_eq!(serial::changed(&map, &zero), [0, 2]);
    assert!(serial::steps(&map, &zero, &recant_opt::cost::estimate).is_empty());
}

#[test]
fn a_region_whose_steps_have_two_masks_is_refused() {
    let src = TWO.replace("{P2}", &0x82F6_3B78u32.to_string());
    let m = recant_mir::parse::parse(&src).expect("parses");
    let rs = pass::regions_under(&m, Place::Main, &ZERO);
    assert_eq!((rs[0].start, rs[0].end), (1, 10));
    let cs = pass::candidates(&m, Place::Main, &rs[0]);
    assert!(cs.iter().all(|c| c.method != Method::Serial));
    // without a contract no slot is clean, and the selects are not read
    let plain = pass::regions(&m, Place::Main);
    for r in &plain {
        let cs = pass::candidates(&m, Place::Main, r);
        assert!(cs.iter().all(|c| c.method != Method::Serial));
    }
}
