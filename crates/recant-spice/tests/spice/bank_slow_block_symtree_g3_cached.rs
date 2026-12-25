//! Issue #774 Gate 3, Step 0 on MSIGaming's cached stores (no ngspice:
//! every run is refused, [`recant_spice::ngspice::RefuseRuns`]).
//!
//! - `gate3_step0_cached_gate1_out_of_sample`: Gate 1's 256-wave SymTree
//!   random block (`symtree-store-752`) cut into 16 disjoint 16-wave
//!   blocks, four at a time put on the rotated shifts: each composite's
//!   rail DC predicted from the other three (the rail's DC conductance
//!   [`G_DC`]) and its odd rails' `c_block` spread.
//! - `gate3_step0_cached_gate2_replay`: Gate 2's 96 stored segments
//!   (`bank-store-symtree-g2`) chained by their restarts, the slow loop's
//!   decisions replayed at seed 0 (Gate 2's holds, exactly) and over 200
//!   seeds (open loop), its counters read against
//!   `tests/data/g2_replay_acc.txt` and its `dV0(0)` against
//!   [`lp::G2_DV0`].
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_symtree_g2::GATE1_STORE;
#[cfg(feature = "opt-in")]
pub(crate) use crate::bank_slow_block_symtree_g2::GATE2_STORE;
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_symtree_g2_rule::held_by;
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_symtree_g3_go::{BY, G2_HELD, design, parse_accs};
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_symtree_g3_loop as lp;
#[cfg(feature = "opt-in")]
use crate::slow_block_fixtures::{LAW, LOOP};
#[cfg(feature = "opt-in")]
use recant_spice::asap7;
use recant_spice::bank::Cx;
#[cfg(feature = "opt-in")]
use recant_spice::bank::Design;
#[cfg(feature = "opt-in")]
use recant_spice::bank_block_cal_run::{c_of, r_quads, symmetry};
#[cfg(feature = "opt-in")]
use recant_spice::bank_cosim::Pattern;
#[cfg(feature = "opt-in")]
use recant_spice::bank_cosim_jobs::{Ctx, cond_deck};
#[cfg(feature = "opt-in")]
use recant_spice::bank_g3_replay as rp;
use recant_spice::bank_g3_replay::Strobes;
use recant_spice::bank_slow::STROBES;
#[cfg(feature = "opt-in")]
use recant_spice::bank_slow::strobe;
use recant_spice::clocks::TICKS;
#[cfg(feature = "opt-in")]
use recant_spice::lal2_chain_jobs::wiring;
#[cfg(feature = "opt-in")]
use recant_spice::lal2_prefix as px;
#[cfg(feature = "opt-in")]
use recant_spice::lal2_wire::Quantile;
#[cfg(feature = "opt-in")]
use recant_spice::ngspice;
#[cfg(feature = "opt-in")]
use recant_spice::vdd_flavor::Cond;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::path::PathBuf;

/// The rails' DC conductance, S: the low end of #754's forensic fit
/// (0.85–1.3 mS), the larger `dV0` per ampere.
#[cfg(feature = "opt-in")]
pub(crate) const G_DC: f64 = 0.85e-3;
/// The rotated shifts mod 8, in `SHIFTS` order.
#[cfg(feature = "opt-in")]
const ROT: [usize; 4] = [6, 0, 2, 4];

/// A scratch store that holds a copy of Gate 2's bench (read only there).
#[cfg(feature = "opt-in")]
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from("/data/Dev/recant/logs-774").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let bench = Path::new(GATE2_STORE).join("symtree-blocks/bench.tsv");
    std::fs::copy(bench, dir.join("bench.tsv")).unwrap();
    dir
}

/// Gate 1's 256-wave SymTree random block, its key checked in the store
/// before it is read; per rail, per cycle, the draw's harmonics.
#[cfg(feature = "opt-in")]
fn gate1_block() -> Vec<Vec<Vec<Cx>>> {
    let dir = scratch("gate1-read");
    let mut c = Ctx::new_at(&asap7::tools_dir(), &dir, 0, Cond::TYPICAL).unwrap();
    c.wiring = wiring(Quantile::Median).unwrap();
    (c.after_waves, c.threads, c.block_waves, c.symtree) = (1, 1, 256, true);
    c.ro_store = Some(PathBuf::from(GATE1_STORE));
    let mut chain = px::chain(&Pattern::Random.waves(257));
    c.apply_cells(&mut chain);
    let deck = cond_deck(c.bench.tools(), c.cond, &c.body(&chain, &c.timing)).unwrap();
    let key = recant_spice::bank_cosim_wire::key("block", Pattern::Random.name(), &deck);
    let bin = Path::new(GATE1_STORE).join(format!("{key}.bin"));
    assert!(bin.exists(), "{} is not in Gate 1's store", bin.display());
    let b = c.blocks_for(&dir, &[Pattern::Random]).unwrap().remove(0);
    assert!(!dir.join(format!("{key}.bin")).exists(), "copied, not read");
    b.rails
        .iter()
        .map(|r| r.iter().map(|y| y.i.clone()).collect())
        .collect()
}

/// The mean of harmonic `k` over cycles `w` of each rail.
#[cfg(feature = "opt-in")]
fn means(rails: &[Vec<Vec<Cx>>], w: std::ops::Range<usize>, k: usize) -> [Cx; TICKS] {
    let n = w.len() as f64;
    std::array::from_fn(|p| {
        rails[p][w.clone()]
            .iter()
            .fold(Cx::default(), |a, y| a + y[k])
            .scale(1.0 / n)
    })
}

/// Rail `p` of the composite of `blocks` (one per shift, `ROT` order).
#[cfg(feature = "opt-in")]
fn composite(blocks: &[[Cx; TICKS]; 4], p: usize) -> Cx {
    (0..4).fold(Cx::default(), |a, s| {
        a + blocks[s][(p + TICKS - ROT[s]) % TICKS]
    })
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads Gate 1's store; no ngspice)"]
fn gate3_step0_cached_gate1_out_of_sample() {
    let _refuse = ngspice::refuse_runs();
    let (d, _) = design();
    let rails = gate1_block();
    assert_eq!(rails[0].len(), 256);
    let blk = |b: usize, k: usize| means(&rails, 16 * b..16 * b + 16, k);
    // four disjoint composites, blocks 4j .. 4j + 3 on the four shifts
    let comp = |j: usize, k: usize| -> [Cx; TICKS] {
        let b = [
            blk(4 * j, k),
            blk(4 * j + 1, k),
            blk(4 * j + 2, k),
            blk(4 * j + 3, k),
        ];
        std::array::from_fn(|p| composite(&b, p))
    };
    let c1: Vec<[f64; TICKS]> = (0..4).map(|j| comp(j, 1).map(|x| c_of(&d, x))).collect();
    let all: [f64; TICKS] = std::array::from_fn(|p| c1.iter().map(|c| c[p]).sum::<f64>() / 4.0);
    let r = r_quads(&all);
    eprintln!(
        "### R_quads {r} (composite c_block fF: {:?})",
        all.map(|c| (c * 1e18).round() / 1e3)
    );
    let mut worst_spread = 0.0f64;
    for (j, c) in c1.iter().enumerate() {
        let (spread, odd, even) = symmetry(c);
        eprintln!(
            "### composite {j}: odd spread {:.4} %, max odd {:.4} fF, max even {:.4} fF",
            100.0 * spread,
            odd * 1e15,
            even * 1e15
        );
        assert!(odd > even, "composite {j}");
        worst_spread = worst_spread.max(spread);
    }
    // out of sample: each composite's DC from the other three
    let i0: Vec<[f64; TICKS]> = (0..4).map(|j| comp(j, 0).map(|x| x.re)).collect();
    let mut rms = [0.0f64; TICKS];
    let mut worst = 0.0f64;
    for j in 0..4 {
        for p in 0..TICKS {
            let cal = (0..4).filter(|x| *x != j).map(|x| i0[x][p]).sum::<f64>() / 3.0;
            let dv = r as f64 * (i0[j][p] - cal) / G_DC;
            rms[p] += dv * dv / 4.0;
            worst = worst.max(dv.abs());
        }
    }
    let sig = rms.map(f64::sqrt);
    let sig_max = sig.iter().copied().fold(0.0, f64::max);
    // the same from the 16 blocks' spread per rail (each slice independent)
    let per: Vec<[f64; TICKS]> = (0..16).map(|b| blk(b, 0).map(|x| x.re)).collect();
    let sd = |p: usize| {
        let m = per.iter().map(|x| x[p]).sum::<f64>() / 16.0;
        (per.iter().map(|x| (x[p] - m).powi(2)).sum::<f64>() / 15.0).sqrt()
    };
    let model = (0..TICKS)
        .map(|p| {
            let v: f64 = ROT
                .iter()
                .map(|s| sd((p + TICKS - s) % TICKS).powi(2))
                .sum();
            r as f64 * (v * (1.0 + 1.0 / 3.0)).sqrt() / G_DC
        })
        .fold(0.0, f64::max);
    eprintln!(
        "### out-of-sample dV0 at G_dc {:.2} mS: 1σ per rail mV {:?}",
        G_DC * 1e3,
        sig.map(|x| (x * 1e7).round() / 1e4)
    );
    eprintln!(
        "### out-of-sample dV0: max 1σ {:.4} mV (16-block model {:.4} mV), worst |dV0| {:.4} mV; worst odd c_block spread {:.4} %",
        sig_max * 1e3,
        model * 1e3,
        worst * 1e3,
        100.0 * worst_spread
    );
    let (made, _) = ngspice::audit();
    assert_eq!(made, 0, "an ngspice run was made");
    assert!(
        sig_max <= 0.025e-3 && model <= 0.025e-3,
        "1σ not well inside 0.05 mV"
    );
    assert!(worst <= 0.05e-3, "a composite's dV0 over 0.05 mV");
    assert!(worst_spread <= 0.02, "odd c_block spread {worst_spread}");
}

/// A stored segment's strobes and phasors per rail and its first and
/// end states.
struct Seg {
    strobes: Vec<Vec<[f64; STROBES]>>,
    v: Vec<Vec<Vec<Cx>>>,
    first: Vec<(String, f64)>,
    end: Vec<(String, f64)>,
}

fn read_seg(text: &str) -> Seg {
    let mut s = Seg {
        strobes: vec![Vec::new(); TICKS],
        v: vec![Vec::new(); TICKS],
        first: Vec::new(),
        end: Vec::new(),
    };
    for l in text.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        match w[0] {
            "f" | "e" => {
                let x = (w[1].to_string(), w[2].parse().unwrap());
                if w[0] == "f" {
                    &mut s.first
                } else {
                    &mut s.end
                }
                .push(x);
            }
            "c" => {
                let ph: usize = w[1].parse().unwrap();
                let v: Vec<f64> = w[w.len() - STROBES..]
                    .iter()
                    .map(|x| x.parse().unwrap())
                    .collect();
                s.strobes[ph].push(std::array::from_fn(|j| v[j]));
                let x = w[2..22].iter().map(|x| x.parse::<f64>().unwrap());
                let x: Vec<f64> = x.collect();
                s.v[ph].push(x.chunks(2).map(|c| Cx::new(c[0], c[1])).collect());
            }
            _ => {}
        }
    }
    s
}

/// Gate 2's strobes per rail in run order from the store at `root`
/// ([`gate2_cycles`]).
fn gate2_strobes(root: &Path) -> Vec<Strobes> {
    gate2_cycles(root).0
}

/// Gate 2's segments in run order from the store at `root`: each one's
/// first state is the end state of the one before (the restart), within
/// 1 µV. Per rail its strobes and its phasors `0 ..= 9` per cycle.
pub(crate) fn gate2_cycles(root: &Path) -> (Vec<Strobes>, Vec<Vec<Vec<Cx>>>) {
    let dir = root.join("bank-slow-block-symtree-g2");
    // an absent store fails the test loudly, never skips it
    assert!(dir.is_dir(), "Gate 2's store {} is absent", dir.display());
    let segs: Vec<Seg> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| read_seg(&std::fs::read_to_string(e.unwrap().path()).unwrap()))
        .collect();
    assert_eq!(segs.len(), 96);
    let gap = |a: &Seg, b: &Seg| {
        a.end
            .iter()
            .zip(&b.first)
            .map(|(x, y)| (x.1 - y.1).abs())
            .fold(0.0, f64::max)
    };
    let next = |i: usize| {
        (0..segs.len())
            .filter(|j| *j != i)
            .find(|j| gap(&segs[i], &segs[*j]) <= 1e-6)
    };
    let head = (0..segs.len())
        .find(|j| (0..segs.len()).all(|i| i == *j || gap(&segs[i], &segs[*j]) > 1e-6));
    let mut order = vec![head.expect("one first segment")];
    while let Some(n) = next(*order.last().unwrap()) {
        order.push(n);
    }
    assert_eq!(order.len(), 96, "the restarts chain every segment");
    let (segs, order) = (&segs, &order);
    let per = |p: usize| order.iter().flat_map(move |i| segs[*i].strobes[p].clone());
    let v = |p: usize| order.iter().flat_map(move |i| segs[*i].v[p].clone());
    let strobes = (0..TICKS).map(|p| per(p).collect()).collect();
    (strobes, (0..TICKS).map(|p| v(p).collect()).collect())
}

/// Step 1.5's controller parity on Gate 2's cached store (panics on a
/// miss, and on an absent store: never skips): the open-loop replay of
/// its strobes at seed 0 makes Gate 2's holds and the committed
/// counters. Returns the strobes.
#[cfg(feature = "opt-in")]
pub(crate) fn gate2_store_parity(d: &Design, tau: f64) -> Vec<Strobes> {
    let rails = gate2_strobes(Path::new(GATE2_STORE));
    assert!(rails.iter().all(|r| r.len() == 1536));
    let held = rp::holds(d, (&LOOP, &LAW), tau, &rails, 0);
    eprintln!("### Gate 2 replay, seed 0: {held:?}");
    assert_eq!(held, G2_HELD, "the replay makes Gate 2's holds");
    let text: String = (0..TICKS)
        .flat_map(|p| {
            rp::counters(d, &LOOP, &rails[p], (p, 0))
                .into_iter()
                .map(move |a| {
                    let k: Vec<String> =
                        a.k.iter()
                            .flat_map(|x| [x[0].to_string(), x[1].to_string()])
                            .collect();
                    format!("{p} {} {}\n", a.dc, k.join(" "))
                })
        })
        .collect();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/g2_replay_acc.txt");
    let head = "# Gate 2 (#754) seed-0 counters per update: ph dc c1 s1 .. c9 s9\n";
    if recant_spice::harness_env::g3_write_accs() {
        std::fs::write(&file, format!("{head}{text}")).unwrap();
    }
    let committed = std::fs::read_to_string(&file).unwrap();
    assert_eq!(committed, format!("{head}{text}"), "committed counters");
    assert_eq!(parse_accs(&committed)[0].len(), 48);
    rails
}

#[test]
#[should_panic(expected = "is absent")]
fn gate3_step0_absent_gate2_store_fails_loudly() {
    gate2_strobes(Path::new("/nonexistent/bank-store-symtree-g2"));
}

#[cfg(feature = "opt-in")]
fn strobe_dv0(d: &Design, v: &[[f64; STROBES]], w: std::ops::Range<usize>) -> f64 {
    let n = (w.len() * STROBES) as f64;
    let e = |c: usize| (0..STROBES).map(move |j| v[c][j] - d.target_at(strobe(c, j)));
    w.flat_map(e).sum::<f64>() / n
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads Gate 2's store; no ngspice)"]
fn gate3_step0_cached_gate2_replay() {
    let _refuse = ngspice::refuse_runs();
    let (d, tau) = design();
    let rails = gate2_store_parity(&d, tau);
    let held = rp::holds(&d, (&LOOP, &LAW), tau, &rails, 0);
    // Gate 2's dV0(0) on its steady cycles, as the closed-loop
    // back-test pins it (no strobes are committed)
    let dv0: Vec<f64> = rails.iter().map(|v| strobe_dv0(&d, v, 8..16)).collect();
    let mv: Vec<f64> = dv0.iter().map(|x| (x * 1e7).round() / 1e4).collect();
    eprintln!("### Gate 2 dV0(0) (strobes, cycles 8..16) mV {mv:?}");
    let off = dv0
        .iter()
        .zip(lp::G2_DV0)
        .any(|(a, b)| (a - b).abs() > 1e-12);
    assert!(!off, "dV0(0) {dv0:?}, pinned {:?}", lp::G2_DV0);
    let (all, each) = rp::monte_carlo(&d, (&LOOP, &LAW), tau, &rails, (0..200, BY));
    let pct: Vec<f64> = each.iter().map(|x| (1000.0 * x).round() / 10.0).collect();
    eprintln!(
        "### Gate 2 strobes, 200 seeds (open loop): 8/8 by {BY} in {:.1} %, per rail % {pct:?}; seed 0 {}/8",
        100.0 * all,
        held_by(&held, BY)
    );
    let target: Vec<Strobes> = vec![rp::offset(&d, 0.0, 1024); TICKS];
    let (on, per) = rp::monte_carlo(&d, (&LOOP, &LAW), tau, &target, (0..200, BY));
    eprintln!(
        "### on-target plant, 200 seeds (open loop): 8/8 by {BY} in {:.1} %, per rail {per:?}",
        100.0 * on
    );
    assert!((on - 0.385).abs() < 1e-9, "{on}");
    assert_eq!(ngspice::audit().0, 0, "an ngspice run was made");
}
