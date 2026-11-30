//! The automatic mapper (slice 5) on real programs that do not fit one
//! PE, or that are forced onto a cluster of `K` PEs per lane: the
//! lifted `suite::arith::isqrt` and `icbrt` (mapped by `map` on its own),
//! and `chacha_quarter_round.rc`, the lifted `kernels::crc32_byte`,
//! `suite::hash::pcg_hash` and `suite::hash::murmur3_word` on a given `K`
//! (`map_on`). Each is checked as `map.rs`'s `check` does it (every
//! output word bit-exact against the native Rust function and the R-MIR
//! interpreter, every unsent variable at 0, a full backward run back to
//! the initial state, no register garbage), with words on the mesh links
//! and every link latch empty after the run; the forced ones also give
//! the one-PE outputs. Each pins its `K`, per-site registers, sent
//! variables and slots.

use crate::map::{QR, crc_records, example, lifted, qr_golden, records, verify};
use recant_engine::config::Topology;
use recant_engine::counters::Activity;
use recant_engine::map::{Mapped, map, map_on};
use recant_engine::op::Dir;
use recant_lift::Lifted;
use recant_lift_suite::{arith, hash};
use recant_mir::wf::{self, Checked};
use recant_workloads::crc32;
use recant_workloads::qgemm::Lcg;

/// The suite, compiled for a 32-bit target.
pub(crate) const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");

/// The boundary inputs of the integer roots: 0, 1, (2^16 - 1)^2 and
/// its neighbour below, all ones.
const ROOTS: [u32; 5] = [0, 1, 0xFFFE_0001, 0xFFFE_0000, 0xFFFF_FFFF];

/// A native one-word function on the argument words.
pub(crate) type Native = fn(&[u32]) -> u32;

/// Map `c` with `map` (`k = None`) or `map_on` on `k` sites, run and
/// check it, with words on the links and every latch empty at the end.
pub(crate) fn spread(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Vec<u32>,
    k: Option<usize>,
) -> (Mapped, Activity) {
    let m = match k {
        None => map(c, recv, lanes),
        Some(k) => map_on(c, recv, lanes, k),
    }
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    let run = m.plan.execute().unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let latches = run.engine.state().latches.iter().flatten();
    assert!(
        latches.clone().all(Option::is_none),
        "{name}: latches empty"
    );
    let g = |_: usize, _: usize, s: &[u32]| Some(golden(s));
    let (m, act) = verify(name, c, recv, lanes, &g, m);
    assert!(act.link_words > 0, "{name}: words on the mesh links");
    (m, act)
}

/// The records of the one-word lifted kernel `l` on 2 lanes: `ROOTS`
/// then random words, 4 records each.
fn root_records(l: &Lifted, seed: u32) -> Vec<Vec<Vec<u32>>> {
    let mut g = Lcg(seed);
    let mut words = ROOTS.to_vec();
    words.extend((0..3).map(|_| g.next_u32()));
    words
        .chunks(4)
        .map(|lane| lane.iter().map(|&x| l.store(&[x])[..1].to_vec()).collect())
        .collect()
}

/// The golden store of the one-output lifted kernel `l`.
pub(crate) fn one_out(l: &Lifted, native: Native) -> impl Fn(&[u32]) -> Vec<u32> {
    let (out, n) = (l.out(), l.inputs.len());
    move |s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = native(&s[..n]);
        w
    }
}

/// Per site: (homed variables, constants, peak temporaries).
pub(crate) type Regs = Vec<(usize, usize, usize)>;

/// `K`, per-site registers, sent variables and slots.
pub(crate) type Shape = (usize, Regs, Vec<usize>, usize);

/// Per-site registers, slots and forward link words.
pub(crate) type Want = (Regs, usize, u64);

/// The [`Shape`] of a mapping.
pub(crate) fn cluster(m: &Mapped) -> Shape {
    let k = m.lanes[0].sites.len();
    (k, m.regs.clone(), m.sent.clone(), m.iteration.len())
}

/// The PEs of each lane.
fn pes(m: &Mapped) -> Vec<Vec<usize>> {
    let lane = |l: &recant_engine::map::Lane| l.sites.iter().map(|s| s.pe).collect();
    m.lanes.iter().map(lane).collect()
}

#[test]
fn the_integer_roots_map_on_a_cluster() {
    let rows: [(&str, Native, Shape, u64); 2] = [
        (
            "suite::arith::isqrt",
            |a| arith::isqrt(a[0]),
            (
                3,
                vec![(16, 7, 4), (16, 7, 4), (15, 6, 4)],
                vec![0, 1],
                1146,
            ),
            1632,
        ),
        (
            "suite::arith::icbrt",
            |a| arith::icbrt(a[0]),
            (
                3,
                vec![(17, 7, 5), (17, 5, 3), (17, 5, 4)],
                vec![0, 1],
                1064,
            ),
            1152,
        ),
    ];
    for (name, native, shape, links) in rows {
        let l = recant_lift::lift(SUITE, name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let c = l.checked().expect("well formed");
        let lanes = root_records(&l, 27);
        let (m, act) = spread(name, &c, &[0], &lanes, &one_out(&l, native), None);
        // one PE: 47 + 17 + 3 and 51 + 13 + 5 registers; 3 sites fit
        assert_eq!(cluster(&m), shape, "{name}");
        assert_eq!(pes(&m), [[0, 1, 2], [3, 7, 11]], "{name}: along the ring");
        // 8 records: 204 and 144 link words a record
        assert_eq!(act.link_words, links, "{name}: link words");
    }
}

#[test]
fn isqrt_maps_on_every_side_and_round_a_corner() {
    let l = recant_lift::lift(SUITE, "suite::arith::isqrt").expect("lifts");
    let c = l.checked().expect("well formed");
    let golden = one_out(&l, |a| arith::isqrt(a[0]));
    let mut g = Lcg(5);
    let lanes = |n: usize, g: &mut Lcg| -> Vec<Vec<Vec<u32>>> {
        (0..n)
            .map(|_| {
                (0..2)
                    .map(|_| l.store(&[g.next_u32()])[..1].to_vec())
                    .collect()
            })
            .collect()
    };
    let (m, _) = spread("isqrt 4 lanes", &c, &[0], &lanes(4, &mut g), &golden, None);
    // 4 lanes allow K <= 3: one lane on each side of the array
    let sides = [[0, 1, 2], [3, 7, 11], [15, 14, 13], [12, 8, 4]];
    assert_eq!(pes(&m), sides);
    assert_eq!(cluster(&m).3, 1146);
    let (m, _) = spread("isqrt K=4", &c, &[0], &lanes(3, &mut g), &golden, Some(4));
    // lane 1 bends round the corner PE 15
    assert_eq!(pes(&m), [[0, 1, 2, 3], [7, 11, 15, 14], [13, 12, 8, 4]]);
    let four = vec![(12, 6, 4), (12, 6, 5), (12, 6, 5), (11, 5, 5)];
    assert_eq!(cluster(&m), (4, four, vec![0, 1], 1226));
    let (m, _) = spread("isqrt K=12", &c, &[0], &lanes(1, &mut g), &golden, Some(12));
    // the whole ring: every ring PE's port, previous and next directions
    assert_eq!(pes(&m), [[0, 1, 2, 3, 7, 11, 15, 14, 13, 12, 8, 4]]);
    assert_eq!(cluster(&m).3, 1950);
    let topo = Topology::DEFAULT;
    let sites = &m.lanes[0].sites;
    for (i, s) in sites.iter().enumerate() {
        let to = |j: usize| {
            Dir::ALL
                .into_iter()
                .find(|&d| topo.neighbour(s.pe, d) == Some(sites[j].pe))
        };
        let mut dirs = vec![s.dir];
        dirs.extend(i.checked_sub(1).map(|j| to(j).expect("prev neighbour")));
        dirs.extend((i + 1 < sites.len()).then(|| to(i + 1).expect("next neighbour")));
        let n = dirs.len();
        dirs.sort();
        dirs.dedup();
        assert_eq!(dirs.len(), n, "PE {}: port, prev and next differ", s.pe);
    }
}

/// Map on one PE and on `k` sites: the same outputs; `map_on(.., 1)`
/// gives `map`'s configuration.
pub(crate) fn forced(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Vec<u32>,
    k: usize,
    want: Want,
) {
    let one = map_on(c, recv, lanes, 1).unwrap_or_else(|e| panic!("{name}: {e}"));
    let auto = map(c, recv, lanes).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(one.plan.config, auto.plan.config, "{name}: map_on 1 is map");
    assert_eq!(one.plan.inputs, auto.plan.inputs, "{name}: map_on 1 is map");
    let base = one.outputs(&one.plan.execute().expect("runs"));
    let (m, act) = spread(name, c, recv, lanes, golden, Some(k));
    let run = m.plan.execute().expect("runs");
    assert_eq!(m.sent, one.sent, "{name}: K={k} sends as one PE");
    assert_eq!(
        m.outputs(&run),
        base,
        "{name}: K={k} gives the one-PE outputs"
    );
    let (regs, slots, links) = want;
    assert_eq!(cluster(&m), (k, regs, one.sent, slots), "{name}: K={k}");
    assert_eq!(act.link_words, links, "{name}: K={k} link words");
}

#[test]
fn the_quarter_round_maps_on_two_and_four_sites() {
    let (_, module) = example("chacha_quarter_round");
    let c = wf::check(&module).expect("well formed");
    let recv = [0, 1, 2, 3];
    let input = records(&mut Lcg(8), &[QR.to_vec()], &recv, 2, 3);
    let two = (vec![(2, 0, 1); 2], 28, 48);
    forced("qr", &c, &recv, &input, &qr_golden, 2, two);
    let four = (vec![(1, 0, 1); 4], 48, 144);
    forced("qr", &c, &recv, &input, &qr_golden, 4, four);
}

#[test]
fn crc32_byte_maps_on_two_and_three_sites() {
    let l = lifted("kernels::crc32_byte");
    let c = l.checked().expect("well formed");
    let out = l.out();
    let golden = move |s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = crc32::update_byte(s[0], s[1] as u8);
        w
    };
    let lanes = crc_records(&l, 34, 2, 3);
    let rows = [
        (2, vec![(13, 2, 2), (12, 2, 3)], 236, 156),
        (3, vec![(9, 2, 2), (9, 2, 3), (7, 2, 3)], 278, 336),
    ];
    for (k, regs, slots, links) in rows {
        let want = (regs, slots, links);
        forced("kernels::crc32_byte", &c, &[0, 1], &lanes, &golden, k, want);
        let mut crc = 0xffff_ffff;
        for &b in b"123456789" {
            let m = map_on(&c, &[0, 1], &[vec![vec![crc, u32::from(b)]]], k).expect("maps");
            let run = m.plan.execute().expect("runs");
            let at = m.sent.iter().position(|&i| i == out).expect("out sent");
            crc = m.outputs(&run)[0][0][at];
        }
        assert_eq!(!crc, 0xCBF4_3926, "K={k}: the CRC-32 check value");
    }
}

#[test]
fn hashes_with_rotations_and_multiplies_map_on_two_sites() {
    let rows: [(&str, Native, Want); 2] = [
        (
            "suite::hash::pcg_hash",
            |a| hash::pcg_hash(a[0]),
            (vec![(4, 3, 1), (3, 2, 3)], 247, 108),
        ),
        (
            "suite::hash::murmur3_word",
            |a| hash::murmur3_word(a[0], a[1]),
            (vec![(4, 2, 1), (3, 5, 1)], 67, 36),
        ),
    ];
    for (name, native, want) in rows {
        let l = recant_lift::lift(SUITE, name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let c = l.checked().expect("well formed");
        let n = l.inputs.len();
        let recv: Vec<usize> = (0..n).collect();
        let mut g = Lcg(61);
        let lanes: Vec<Vec<Vec<u32>>> = (0..2)
            .map(|_| {
                (0..3)
                    .map(|_| {
                        let args: Vec<u32> = (0..n).map(|_| g.next_u32()).collect();
                        l.store(&args)[..n].to_vec()
                    })
                    .collect()
            })
            .collect();
        forced(name, &c, &recv, &lanes, &one_out(&l, native), 2, want);
    }
}
