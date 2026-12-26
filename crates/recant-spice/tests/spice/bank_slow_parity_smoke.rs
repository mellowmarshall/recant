//! Issue #774 Gate 3c, Law (b) S9/S10: the pre-registered 32-cycle
//! closed-loop smoke check (`c = 32 .. 63`, four 8-cycle segments, seed 0)
//! of the parity-mode run ([`recant_spice::bank_slow_parity_run`]) on a
//! scratch copy of Gate 3's store (`RECANT_G3_STORE`, never the original):
//! seg 0 and seg 1 are its stored segments (runs refused). Writes the
//! per-cycle TSV, the drive log and the summary to [`OUT`], then judges
//! T0 (integrity), T1 (the controller's first update), T2 (the plant
//! model, `D = smoke − unperturbed` when [`UNPERTURBED`] is there) and T3
//! (the sanity envelope over `c = 48 .. 63`).
use crate::bank_slow_block_symtree_g2_rule::integrity;
use crate::slow_block_fixtures::{GIB, PLAN, rot_logic};
use recant_spice::bank_cosim_rot::LEG_8;
use recant_spice::bank_slow_parity::M;
use recant_spice::bank_slow_parity_run::{ParityRun, seam_flank};
use recant_spice::ngspice_budget::Ledger;

#[cfg(feature = "opt-in")]
pub(crate) const OUT: &str = "/data/Dev/recant/scratch-g3-parity-smoke";
/// Pre-registered T0 smoke seam bar (#774): every restart from `c32` onward
/// (window `c32` and `FinBallast` onset `c48` included, 8-cycle flanks) must
/// stay at or below `1.5×`, stricter than Gate 2/3's `Integrity::MAX_SEAM`.
const T0_MAX_SEAM: f64 = 1.5;

pub(crate) fn t0(
    d: &recant_spice::bank::Design,
    r: &ParityRun,
    fb: &recant_spice::bank_ballast::FinBallast,
    ledger: &Ledger,
    f: &mut Vec<String>,
    s: &mut String,
) {
    let l = &r.looped;
    let total = l.cycles[0].len();
    for g in &l.segments {
        let lg = g.logic.as_ref();
        let ok_units = lg.map_or(0, |g| g.units.iter().filter(|u| u.functional()).count());
        let n_units = lg.map_or(0, |g| g.units.len());
        let line = format!(
            "T0 seg {}: cached {}, wall {:.1} s, peak {:.3} GiB, jump {:?}, units {ok_units}/{n_units}, used {:?}",
            g.first,
            g.cached,
            g.meta.wall,
            g.meta.peak as f64 / GIB,
            g.jump,
            lg.map(|g| g.used())
        );
        eprintln!("### {line}");
        s.push_str(&format!("{line}\n"));
        if g.first < 32 && !g.cached {
            f.push(format!("T0 seg {} was not a store hit", g.first));
        }
        if !g.cached && g.meta.wall > 1150.0 {
            f.push(format!(
                "T0 seg {} wall {:.0} s > 1,150",
                g.first, g.meta.wall
            ));
        }
    }
    for at in l.segments.iter().map(|g| g.first).filter(|&a| a >= M) {
        let Some(x) = seam_flank(d, &l.cycles, at, LEG_8.cycles) else {
            continue;
        };
        let line = format!(
            "T0 seam {at} ({}-cycle flanks): amp {:.2}x {:?}, deg {:.2}x {:?}",
            LEG_8.cycles, x.amp_ratio, x.amp, x.deg_ratio, x.deg
        );
        eprintln!("### {line}");
        s.push_str(&format!("{line}\n"));
        if !(x.amp_ratio.is_finite()
            && x.deg_ratio.is_finite()
            && x.amp_ratio <= T0_MAX_SEAM
            && x.deg_ratio <= T0_MAX_SEAM)
        {
            f.push(line);
        }
    }
    let ig = integrity(d, l, (fb, total), ledger);
    let logic = ig.logic && rot_logic(l);
    let (ig_fails, _) = ig.parity_fails(r, total, logic);
    s.push_str(&format!(
        "T0 integrity: res {:.3e}, jump {:.3e} V, judged passive seam {:.2}x, logic {logic}, failures {ig_fails:?}\n",
        ig.res, ig.jump, ig.seams
    ));
    f.extend(ig_fails);
}

#[test]
fn t0_seam_bar_rejects_1p59x_at_c48_while_integrity_passes() {
    use crate::bank_slow_block_symtree_g3_go::{design, pair};
    use crate::bank_slow_parity_unit::steps_and_law;
    use recant_spice::{
        bank::{Cx, ORDER},
        bank_ballast::{self as bb, FinBallast},
        bank_ballast_deck::BalCycle,
        bank_cosim::{CoCycle, Drive},
        bank_cosim_rot::segment_chain,
        bank_slow::STROBES,
        bank_slow_block::{Jump, Looped, SegRun},
        bank_slow_block_seg::{Meta, PhaseCycle},
        bank_slow_parity::ParityCtl,
        bank_slow_parity_run::Update,
        bank_trace::Stage,
        lal2_chain_logic::{Logic, UnitLogic},
        lal2_chain_run::unit_names,
    };

    let (d, _) = design();
    let st = Stage::of_data().unwrap();
    let fb = FinBallast::new(&bb::trace(), 64, &st, (&pair().nmos, d.pick.vdd)).unwrap();
    assert!(fb.toggles(48) > 0, "c48 must be a FinBallast onset");
    let (_, law) = steps_and_law();
    let units = unit_names(&segment_chain(0, PLAN).unwrap())
        .into_iter()
        .map(|name| UnitLogic {
            name,
            start: 0.0,
            swing: 0.0,
            track: 0.0,
            rule: 0.0,
        })
        .collect();
    let logic = Logic { units };
    let mut base_v = vec![Cx::default(); ORDER + 1];
    base_v[0] = Cx::new(0.5 * d.pick.vdd, 0.0);
    for k in d.bank.harmonics() {
        base_v[k] = d.target(k);
    }
    let bal = BalCycle {
        delivered: 0.0,
        recovered: 0.0,
        gate: 0.0,
        gate_net: 0.0,
    };
    let upd = Update {
        cycle: 31,
        window: true,
        sums: [0.0; 2],
        ctl: ParityCtl::new(law),
        a: [[0.0; 11]; 8],
    };
    let drv = Drive {
        j: Vec::new(),
        dc: 0.0,
    };
    let ledger = Ledger::default();
    let eval = |bump_at: Option<usize>| {
        let mk_cycle = |ph: usize, c: usize| {
            let mut v = base_v.clone();
            let bump = if ph == 0 && bump_at.is_some_and(|at| c >= at) {
                0.59e-3
            } else {
                0.0
            };
            v[3] = v[3].scale(1.0 + 1e-3 * c as f64 + bump);
            let co = CoCycle {
                v,
                wave: 0.0,
                band: 0.0,
                res: 0.0,
                delivered: 1.0,
                recovered: 1.0,
                block: (0.0, 0.0),
                sustained: 0.0,
                stored: (0.0, 0.0),
            };
            PhaseCycle {
                co,
                strobed: vec![0.0; STROBES],
            }
        };
        let cycles = (0..8)
            .map(|ph| (0..64).map(|c| mk_cycle(ph, c)).collect())
            .collect();
        let meta = Meta {
            wall: 800.0,
            peak: 0,
            points: 0,
        };
        let jump0 = Jump {
            bank: 0.0,
            block: 0.0,
            ballast: 0.0,
        };
        let segments = [0, 16, 32, 40, 48, 56]
            .into_iter()
            .map(|first| SegRun {
                first,
                meta,
                cached: first < M,
                jump: (first > 0).then_some(jump0),
                logic: Some(logic.clone()),
            })
            .collect();
        let looped = Looped {
            cycles,
            drives: vec![vec![drv.clone(); 6]; 8],
            held: vec![None; 8],
            segments,
            ballast: vec![vec![bal; 64]; 8],
        };
        let r = ParityRun {
            looped,
            log: vec![upd.clone(); 5],
            holds: vec![(0, 0); 8],
        };
        let ig = integrity(&d, &r.looped, (&fb, 64), &ledger);
        let (ig_f, dropped) = ig.parity_fails(&r, 64, ig.logic && rot_logic(&r.looped));
        let (mut f, mut s) = (Vec::new(), String::new());
        t0(&d, &r, &fb, &ledger, &mut f, &mut s);
        (ig.term_fails(true), ig_f, dropped, f)
    };
    // 1.59x seam at c48 (FinBallast onset) and c32 (window): Integrity passes, T0 is NO-GO.
    for at in [48, 32] {
        let (terms, ig_f, dropped, f) = eval(Some(at));
        assert!(
            terms.is_empty() && ig_f.is_empty() && dropped == 1,
            "c{at}: {terms:?} {ig_f:?} {dropped}"
        );
        assert_eq!(f.len(), 1, "c{at}: {f:?}");
        let want = format!("T0 seam {at} (8-cycle flanks): amp 1.59x");
        assert!(f[0].starts_with(&want), "c{at}: {}", f[0]);
    }
    // Smooth run (all seams 1.00x <= 1.5x) passes T0 (GO).
    let (terms0, ig0, dropped0, f0) = eval(None);
    assert!(
        terms0.is_empty() && ig0.is_empty() && dropped0 == 1 && f0.is_empty(),
        "{terms0:?} {ig0:?} {dropped0} {f0:?}"
    );
}
