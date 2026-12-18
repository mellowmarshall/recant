//! The swap fallback of by slots is bounded (issue #2155). With no
//! direct order, by slots tried one swap of every pair of changed slots,
//! about t²/2 greedy orders, and a region of 75 changed slots ran for
//! minutes. Above `synth::MAX_SWAP` changed slots it now gives `None` at
//! once; at the cap, a map that needs one swap still gives that swap,
//! then the order of the swapped map. The maps come from seeded steps,
//! read by the crate's own emitter and region reading.

use recant_mir::ir::Value;
use recant_opt::gf2::{Affine, Bits, Mat32, rotl32};
use recant_opt::synth::{self, MAX_SWAP, Step};
use recant_opt::{cost, emit, region, serial};

/// A seeded xorshift64 generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn word(&mut self) -> u32 {
        (self.next() >> 32) as u32
    }

    /// A slot of `0..t` other than `a`.
    fn other(&mut self, a: usize, t: usize) -> usize {
        (a + 1 + self.below(t - 1)) % t
    }

    /// A rotation amount in `1..32`.
    fn amount(&mut self) -> u32 {
        1 + self.below(31) as u32
    }

    /// A rotation, the identity included.
    fn rot(&mut self) -> Mat32 {
        rotl32(self.below(32) as u32)
    }
}

fn xor(slot: usize, terms: Vec<(usize, Mat32)>, k: u32) -> Step {
    Step::Xor { slot, terms, k }
}

/// The map of `steps` on `m` slots: the instructions they emit, read as
/// a region is.
fn meaning(steps: &[Step], m: usize) -> Affine {
    let inputs: Vec<Value> = (0..m as u32).map(Value).collect();
    let mut next = m as u32;
    let mut fresh = || {
        next += 1;
        Value(next)
    };
    let (code, ends) = emit::instrs(steps, &inputs, &mut fresh);
    region::meaning_under(&code, &inputs, &ends, &vec![0; m]).expect("linear steps")
}

/// The number of slots of `map` on `m` slots whose word changes.
fn changed(map: &Affine, m: usize) -> usize {
    let n = 32 * m;
    (0..m)
        .filter(|&i| {
            map.c.word(i) != 0
                || (0..32).any(|r| map.m.rows[32 * i + r] != Bits::unit(n, 32 * i + r))
        })
        .count()
}

/// `n` seeded steps on slots `0..t`: an xor into a slot of a rotation
/// of another, a rotation, a swap or a constant; then a constant into
/// each slot.
fn scramble(rng: &mut Rng, t: usize, n: usize) -> Vec<Step> {
    let mut out: Vec<Step> = (0..n)
        .map(|_| {
            let a = rng.below(t);
            match rng.below(4) {
                0 => {
                    let b = rng.other(a, t);
                    xor(a, vec![(b, rng.rot())], 0)
                }
                1 => Step::Rot {
                    slot: a,
                    k: rng.amount(),
                },
                2 => Step::Swap(a, rng.other(a, t)),
                _ => xor(a, Vec::new(), rng.word()),
            }
        })
        .collect();
    out.extend((0..t).map(|i| xor(i, Vec::new(), rng.word() | 1)));
    out
}

/// Each slot of `0..t` written once, in a seeded order: `x ^= Σ R(x_j)
/// ^ k` from one to three other slots not in `unread`, with a rotation
/// of `x` before, after or not at all. Such a map has an order by slots
/// by construction.
fn write_once(rng: &mut Rng, t: usize, unread: &[usize]) -> Vec<Step> {
    let mut slots: Vec<usize> = (0..t).collect();
    for i in (1..t).rev() {
        slots.swap(i, rng.below(i + 1));
    }
    let read: Vec<usize> = (0..t).filter(|j| !unread.contains(j)).collect();
    let mut out = Vec::new();
    for s in slots {
        let turn = Step::Rot {
            slot: s,
            k: rng.amount(),
        };
        let place = rng.below(3);
        if place == 0 {
            out.push(turn.clone());
        }
        let mut terms: Vec<(usize, Mat32)> = Vec::new();
        for _ in 0..=rng.below(3) {
            let j = read[rng.below(read.len())];
            if j != s && terms.iter().all(|(i, _)| *i != j) {
                terms.push((j, rng.rot()));
            }
        }
        out.push(xor(s, terms, rng.word()));
        if place == 1 {
            out.push(turn);
        }
    }
    out
}

/// A map on `t` slots that needs one swap: `swap(a, b)` with `a < b`,
/// then [`write_once`] steps that read neither `a` nor `b`. Then `y_a`
/// and `y_b` read `x_b` and `x_a` but not their own slot's word, so no
/// order starts, and only that one swap first gives one. It gives `a`,
/// `b`, the map, and the map of the steps after the swap (the map with
/// its columns `a` and `b` exchanged).
fn needs_swap(rng: &mut Rng, t: usize) -> (usize, usize, Affine, Affine) {
    let a = rng.below(t);
    let b = rng.other(a, t);
    let (a, b) = (a.min(b), a.max(b));
    let once = write_once(rng, t, &[a, b]);
    let all: Vec<Step> = [Step::Swap(a, b)].into_iter().chain(once.clone()).collect();
    (a, b, meaning(&all, t), meaning(&once, t))
}

/// The order by slots of `map`, which needs no swap.
fn direct(map: &Affine, t: usize) -> Vec<Step> {
    let steps = synth::by_slots(map, t, &cost::estimate).expect("an order by slots");
    assert!(steps.iter().all(|s| !matches!(s, Step::Swap(..))));
    steps
}

/// A region of 75 changed slots with no direct order gives `None` within
/// 2 s (the search of all swaps took about 6 s in a debug build).
#[test]
fn a_wide_region_with_no_direct_order_is_left_at_once() {
    let (m, t) = (80, 75);
    let map = meaning(&scramble(&mut Rng(0x2155_0075), t, 4 * t), m);
    assert_eq!(changed(&map, m), t);
    assert!(t > MAX_SWAP);
    let start = std::time::Instant::now();
    assert_eq!(synth::by_slots(&map, m, &cost::estimate), None);
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}

#[test]
fn one_slot_above_the_cap_a_needed_swap_is_not_tried() {
    let t = MAX_SWAP + 1;
    let (_, _, map, once) = needs_swap(&mut Rng(0x2155_0001), t);
    assert_eq!(changed(&map, t), t);
    direct(&once, t);
    assert_eq!(synth::by_slots(&map, t, &cost::estimate), None);
}

#[test]
fn at_the_cap_a_needed_swap_is_found_then_the_order_of_the_swapped_map() {
    let t = MAX_SWAP;
    let (a, b, map, once) = needs_swap(&mut Rng(0x2155_0000), t);
    assert_eq!(changed(&map, t), t);
    let want: Vec<Step> = [Step::Swap(a, b)]
        .into_iter()
        .chain(direct(&once, t))
        .collect();
    let steps = synth::by_slots(&map, t, &cost::estimate).expect("one swap, then an order");
    assert_eq!(steps, want);
    assert!(serial::agrees(&steps, &map, &vec![0; t]));
}
