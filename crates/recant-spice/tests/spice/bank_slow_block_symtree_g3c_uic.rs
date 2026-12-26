//! Issue #774 Gate 3c on #803's complete-OP `uic` restarts
//! (`bank_slow_block_uic`; `bank_slow_block_symtree_g3::coupled_ctx` sets
//! `Ctx::uic_restart`), on `RECANT_G3_STORE`.
//!
//! - `gate3c_seg1_deck_passes_uic_check_deck` (Tier 1, no tools): Gate 3c's
//!   segment-1 restart deck (rotated SymTree block, #383's traps, the
//!   2,048-cycle ballast plan) passes `uic::check_deck`.
//! - `gate3c_uic_complete_seg1_parity`: segment 0 and the non-`uic`
//!   segment 1 read from the store (every run refused), then segment 1 on
//!   `uic` (run once, after that read: Step 2 reads it), and the parity
//!   and integrity bars of `uic` segment 1 against the stored one.
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_ballast_cal::status;
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_symtree_g3::{self as g3, SEED, seg_deck};
use crate::bank_slow_block_symtree_g3_go::{design, pair};
#[cfg(feature = "opt-in")]
use crate::bank_slow_block_uic_parity::parse_end_state;
#[cfg(feature = "opt-in")]
use crate::slow_block_fixtures::{GIB, LAW, LOOP};
use crate::slow_block_fixtures::{PLAN, fets};
use recant_spice::bank::{Cx, Load, ORDER};
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_ballast_deck as bbd;
#[cfg(feature = "opt-in")]
use recant_spice::bank_card_key::{bench_fingerprint, model_text};
use recant_spice::bank_cosim::{self as bc, Drive, Split};
#[cfg(feature = "opt-in")]
use recant_spice::bank_cosim_coupled::cosim_tmax;
use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
#[cfg(feature = "opt-in")]
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_cosim_jobs::{block_body, set_cells};
use recant_spice::bank_cosim_rot::segment_chain;
#[cfg(feature = "opt-in")]
use recant_spice::bank_cosim_rot::{LABEL, covers_slices};
#[cfg(feature = "opt-in")]
use recant_spice::bank_g3_pass2b::reading;
#[cfg(feature = "opt-in")]
use recant_spice::bank_slow_block::{self as sb, Plant, seam};
#[cfg(feature = "opt-in")]
use recant_spice::bank_slow_block_seg::KeySpec;
use recant_spice::bank_slow_block_seg::{self as seg, SEGMENT};
use recant_spice::bank_slow_block_uic as uic;
use recant_spice::bank_trace::Stage;
use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_wire::Quantile;
#[cfg(feature = "opt-in")]
use recant_spice::ngspice;
#[cfg(feature = "opt-in")]
use recant_spice::ngspice_budget::{Ledger, check, recording};
#[cfg(feature = "opt-in")]
use std::path::PathBuf;

/// The 8 rails of an R-C stand-in block on `d` (the deck's shape only).
fn stand_in(d: &recant_spice::bank::Design, tau: f64) -> Vec<Banked> {
    let blk = Load { c: 12e-15, tau };
    let mut i = vec![Cx::default(); ORDER + 1];
    for k in d.bank.harmonics() {
        i[k] = blk.y(d.w(k)) * d.target(k);
    }
    let s = Split::new(d, i[1], tau);
    (0..TICKS)
        .map(|ph| Banked {
            ph,
            split: s,
            drive: Drive::locked(d, &s, &i),
            control: None,
            even: Some(Default::default()),
        })
        .collect()
}

#[test]
fn gate3c_seg1_deck_passes_uic_check_deck() {
    let (d, tau) = design();
    let (t, pr) = (bc::timing(&px::PICKS[0]), pair());
    let w = wiring(Quantile::Median).unwrap();
    let st = Stage::of_data().unwrap();
    let fb = FinBallast::new(&bb::trace(), PLAN, &st, (&pr.nmos, t.vdd)).unwrap();
    let rails = fb.rails(&d, &stand_in(&d, tau)).unwrap();
    let deck = |first: usize| {
        let mut ch = segment_chain(first, PLAN).unwrap();
        set_cells(&mut ch, false, true);
        ch.check().unwrap();
        let body = block_body((&ch, &pr, Some(&w)), (&t, None), None);
        let own = coupled_deck(&body, &d, &t, &rails).unwrap();
        let own = bbd::patch(&own, (&d, &t), &rails, &fb, (first, SEGMENT));
        let mut names = seg::bank_states(&d, &rails);
        names.extend(seg::block_states(&body));
        names.extend(bbd::ballast_states(&rails, &fb));
        (own, names)
    };
    let (own0, names0) = deck(0);
    let (own1, names1) = deck(SEGMENT);
    assert_eq!(names0, names1, "segment 0's end state is segment 1's");
    assert_eq!((fets(&own0), fets(&own1)), (2352, 2352));
    let state: seg::State = names1.into_iter().map(|n| (n, 0.35)).collect();
    let mut text = seg::restart(&own1, &state);
    text.push_str(&bbd::meter_ic(&rails));
    uic::check_deck(&own0).unwrap();
    uic::check_deck(&text).unwrap();
    // segment 0 (no state) never runs on `uic`: its key stays
    assert!(!uic::active(true, false) && uic::active(true, true));
}

/// The store file of segment `first`'s deck `deck` on `cx` (`uic` keyed
/// as `use_uic`).
#[cfg(feature = "opt-in")]
fn seg_path(cx: &Ctx, (deck, first, use_uic): (&str, usize, bool)) -> PathBuf {
    let (t, b) = (&cx.timing, &cx.bench);
    let model = model_text(b.tools()).unwrap();
    let spec = KeySpec {
        pattern: LABEL,
        deck,
        steps: cx.cosim_steps.unwrap_or(bc::STEPS),
        tmax: cosim_tmax(t.cycle(), cx.tmax(t), cx.cosim_steps),
        timing: t,
        first,
        cond: cx.cond,
        bench: bench_fingerprint(&b.setup, b.tg.shift),
        model: &model,
        uic: use_uic,
    };
    let dir = g3::store().join("bank-slow-block-symtree-g3");
    dir.join(format!(
        "{}.txt",
        seg::key_with(&spec, cx.check_logic).unwrap()
    ))
}

/// `x`, asserted finite (a NaN would drop silently under `f64::max`/`>`).
#[cfg(feature = "opt-in")]
fn fin(x: f64, what: &str) -> f64 {
    assert!(x.is_finite(), "{what} is not finite: {x}");
    x
}

/// The max of `it`; every item must be finite.
#[cfg(feature = "opt-in")]
fn max_abs(it: impl Iterator<Item = f64>) -> f64 {
    it.fold(0.0, |m, x| m.max(fin(x, "max_abs item")))
}

/// The end-state group of node `n`: `0` the bank's rail and bus nodes
/// (`bk*`, `l*`), `1` its motional and gyrator resonator nodes (`x*`,
/// `b*`), `2` the block, `3` the ballast.
#[cfg(feature = "opt-in")]
fn group(n: &str, bank: &[String], held: &[String]) -> usize {
    let n_ = n.to_string();
    if bank.contains(&n_) {
        if n.starts_with("bk") || n.starts_with('l') {
            0
        } else if n.starts_with(['x', 'b']) {
            1
        } else {
            panic!("bank node {n} is in no group")
        }
    } else if held.contains(&n_) {
        3
    } else {
        2
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (Gate 3's store; runs uic segment 1 once)"]
fn gate3c_uic_complete_seg1_parity() {
    let ledger = Ledger::default();
    let ux = g3::coupled_ctx();
    assert!(ux.uic_restart, "Gate 3c's context restarts on uic");
    let mut bx = g3::coupled_ctx();
    bx.uic_restart = false;
    let d = &ux.design;
    let (p, fb, _) = crate::bank_slow_block_symtree_g3b::exact_plant(&ux, &ledger);
    let dir = g3::store().join("bank-slow-block-symtree-g3");
    let total = 2 * SEGMENT;
    assert_eq!(total, LOOP.m, "no drive update inside segments 0 and 1");
    // (a), (b): segment 0 and the non-uic segment 1, read (runs refused)
    let pb = Plant {
        cx: &bx,
        pattern: p.pattern,
        rails: p.rails.clone(),
        ballast: p.ballast.clone(),
    };
    let base = {
        let _refuse = ngspice::refuse_runs();
        sb::run(&pb, (&LOOP, &LAW), (total, SEED), &dir).unwrap()
    };
    assert!(base.segments[0].cached, "seg 0 not read");
    assert!(base.segments[1].cached, "non-uic seg 1 not read");
    assert_eq!(ngspice::audit().0, 0, "a run was made before uic seg 1");
    // the stored files: seg 0's end state starts seg 1
    let rails = fb.rails(d, &p.rails).unwrap();
    let own0 = seg_deck(&ux, &rails, &fb, (0, total)).0;
    let end0 = parse_end_state(&seg_path(&ux, (&own0, 0, false)));
    assert!(!end0.is_empty(), "seg 0's end state");
    let own1 = seg_deck(&ux, &rails, &fb, (SEGMENT, total)).0;
    let text1 = seg::restart(&own1, &end0) + &bbd::meter_ic(&rails);
    uic::check_deck(&text1).unwrap();
    let base1 = seg_path(&ux, (&text1, SEGMENT, false));
    let uic1 = seg_path(&ux, (&text1, SEGMENT, true));
    assert!(base1.exists(), "missing {}", base1.display());
    assert_ne!(base1, uic1);
    // (c): uic seg 1 (seg 0 read again)
    let u = recording(&ledger, || {
        sb::run_progress(&p, (&LOOP, &LAW), (total, SEED), &dir, |x| status(d, x))
    })
    .unwrap();
    assert!(u.segments[0].cached, "seg 0 was run again");
    assert!(uic1.exists(), "missing {}", uic1.display());
    let fresh = !u.segments[1].cached;
    // (d): end state per group (rails, resonators, block, ballast)
    let bank = seg::bank_states(d, &rails);
    let held = bbd::ballast_states(&rails, &fb);
    let (e_b, e_u) = (parse_end_state(&base1), parse_end_state(&uic1));
    assert_eq!(e_b.len(), e_u.len());
    let (mut end, mut count) = ([0.0f64; 4], [0usize; 4]);
    for ((n1, v1), (n2, v2)) in e_b.iter().zip(&e_u) {
        assert_eq!(n1, n2);
        let g = group(n1, &bank, &held);
        count[g] += 1;
        end[g] = end[g].max(fin((v1 - v2).abs(), "end state Δ"));
    }
    // harmonics, strobes, band, dV0, H_odd, energy (cycle 0 and 1 .. 15)
    let (mut harm, mut strobe, mut e0, mut e_steady) = (0.0f64, 0.0f64, (0.0f64, 0), 0.0f64);
    let (mut band, mut dv0, mut h_odd) = ((0.0f64, 0.0f64), 0.0f64, 0.0f64);
    let (mut r0, mut del0) = ([(0.0f64, 0.0f64); TICKS], (0.0f64, 0));
    let zero = vec![Cx::default(); ORDER + 1];
    for ph in 0..TICKS {
        let (a0, b0) = (&base.cycles[ph][SEGMENT], &u.cycles[ph][SEGMENT]);
        let del = fin(a0.co.delivered, "cycle 0 delivered").abs().max(1e-18);
        r0[ph] = (a0.co.residual(), b0.co.residual() / del);
        let dd = fin(
            (a0.co.delivered - b0.co.delivered).abs() / del,
            "cycle 0 Δdel",
        );
        if dd > del0.0 {
            del0 = (dd, ph);
        }
        for c in SEGMENT..2 * SEGMENT {
            let (a, b) = (&base.cycles[ph][c], &u.cycles[ph][c]);
            harm = harm.max(max_abs(
                a.co.v.iter().zip(&b.co.v).map(|(x, y)| (*x - *y).abs()),
            ));
            strobe = strobe.max(max_abs(
                a.strobed.iter().zip(&b.strobed).map(|(x, y)| (x - y).abs()),
            ));
            band = (
                band.0.max(fin(a.co.band, "base band")),
                band.1.max(fin(b.co.band, "uic band")),
            );
            let (ra, rb) = (reading(d, &a.co.v, &zero), reading(d, &b.co.v, &zero));
            dv0 = dv0.max(fin((ra.dv0 - rb.dv0).abs(), "dV0 Δ"));
            h_odd = h_odd.max(fin((ra.h_odd - rb.h_odd).abs(), "H_odd Δ"));
            let (ba, bu) = (&base.ballast[ph][c], &u.ballast[ph][c]);
            let del = fin(a.co.delivered, "delivered").abs().max(1e-18);
            let erel = max_abs(
                [
                    (a.co.delivered, b.co.delivered),
                    (a.co.recovered, b.co.recovered),
                    (a.co.res, b.co.res),
                    (a.co.sustained, b.co.sustained),
                    (ba.delivered, bu.delivered),
                    (ba.recovered, bu.recovered),
                    (ba.gate, bu.gate),
                    (ba.gate_net, bu.gate_net),
                ]
                .into_iter()
                .map(|(x, y)| (x - y).abs() / del),
            );
            if c == SEGMENT && erel > e0.0 {
                e0 = (erel, ph);
            } else if c > SEGMENT {
                e_steady = e_steady.max(erel);
            }
        }
    }
    let res_base = max_abs(r0.iter().map(|x| x.0.abs()));
    let res_uic = max_abs((0..TICKS).map(|ph| u.cycles[ph][SEGMENT].co.residual().abs()));
    let res_rel = max_abs(r0.iter().map(|x| x.1.abs()));
    // logic over all 16 cycles and units of seg 1
    let (lb, lu) = (
        base.segments[1].logic.as_ref().expect("base seg 1 logic"),
        u.segments[1].logic.as_ref().expect("uic seg 1 logic"),
    );
    assert_eq!(lb.units.len(), lu.units.len());
    let names: Vec<String> = lu.units.iter().map(|x| x.name.clone()).collect();
    assert!(covers_slices(&segment_chain(0, PLAN).unwrap(), &names));
    let mut dl = [0.0f64; 5];
    let mut regress = 0;
    for (a, b) in lb.units.iter().zip(&lu.units) {
        assert_eq!(a.name, b.name);
        regress += usize::from(a.functional() && !b.functional());
        let pairs = [
            (a.used(), b.used()),
            (a.start, b.start),
            (a.swing, b.swing),
            (a.track, b.track),
            (a.rule, b.rule),
        ];
        for (m, (x, y)) in dl.iter_mut().zip(pairs) {
            *m = m.max(fin((x - y).abs(), "logic Δ"));
        }
    }
    let j = u.segments[1].jump.expect("seg 1 jump");
    for x in [j.bank, j.block, j.ballast] {
        fin(x, "jump");
    }
    let (s_u, s_b) = (
        seam(d, &u.cycles, SEGMENT).unwrap(),
        seam(d, &base.cycles, SEGMENT).unwrap(),
    );
    for x in [s_u.amp_ratio, s_u.deg_ratio, s_b.amp_ratio, s_b.deg_ratio] {
        fin(x, "seam ratio");
    }
    let (wall_base, wall) = (base.segments[1].meta.wall, u.segments[1].meta.wall);
    let ok_b = lb.units.iter().filter(|x| x.functional()).count();
    let ok_u = lu.units.iter().filter(|x| x.functional()).count();
    eprintln!(
        "### GATE 3c UIC SEG 1 PARITY (fresh {fresh}):\n\
         - end max|Δ| bank rails {:.3e} V (<= 1e-6, {} nodes), resonators {:.3e} V (<= 5e-6, {} nodes), block {:.3e} V (<= 1e-5, {} nodes), ballast {:.3e} V (<= 1e-5, {} nodes)\n\
         - harmonics {harm:.3e} V (<= 1e-6), strobes {strobe:.3e} V (<= 1e-6)\n\
         - worst band base {:.4e} uic {:.4e}; max|Δ| dV0 {dv0:.3e} V, H_odd {h_odd:.3e} V\n\
         - cycle 0 conservation: max|res| uic {res_uic:.3e} J <= base {res_base:.3e} J; max|res_uic|/del {res_rel:.3e} (<= 6e-5)\n\
         - cycle 0 max|Δdel|/del {:.3e} on φ{} (<= 2e-4); max|Δ|/del of all 8 {:.3e} on φ{} (<= 2e-4)\n\
         - energy max|Δ|/del cycles 1..15 {e_steady:.3e} (<= 1e-5)\n\
         - logic: functional {}/{} units {}/{} of {}, regressions {regress}, used {:.4}/{:.4}, max|Δ| used {:.3e} start {:.3e} swing {:.3e} track {:.3e} rule {:.3e} (used <= 1e-5, volts <= 1e-6)\n\
         - jump bank {:.3e} block {:.3e} ballast {:.3e} V (<= 1e-6)\n\
         - seam uic amp {:.2}x deg {:.2}x (<= 3.0); base amp {:.2}x deg {:.2}x\n\
         - wall (logged only): base seg 1 {wall_base:.1} s, uic seg 1 {wall:.1} s, speedup base/uic {:.2}x, peak {:.3} GiB",
        end[0],
        count[0],
        end[1],
        count[1],
        end[2],
        count[2],
        end[3],
        count[3],
        band.0,
        band.1,
        del0.0,
        del0.1,
        e0.0,
        e0.1,
        lb.functional(),
        lu.functional(),
        ok_b,
        ok_u,
        lu.units.len(),
        lb.used(),
        lu.used(),
        dl[0],
        dl[1],
        dl[2],
        dl[3],
        dl[4],
        j.bank,
        j.block,
        j.ballast,
        s_u.amp_ratio,
        s_u.deg_ratio,
        s_b.amp_ratio,
        s_b.deg_ratio,
        wall_base / wall,
        u.segments[1].meta.peak as f64 / GIB
    );
    assert!(
        e0.0.is_finite() && e0.0 <= 2e-4,
        "cycle 0 energy {:e} on φ{}",
        e0.0,
        e0.1
    );
    assert_eq!(
        count[0] + count[1],
        bank.len(),
        "a bank node is not in the end state"
    );
    assert_eq!(
        (count[0], count[1]),
        (16, 128),
        "unexpected bank node split"
    );
    assert!(end[0] <= 1e-6, "bank rail end {:e}", end[0]);
    assert!(end[1] <= 5e-6, "bank resonator end {:e}", end[1]);
    assert!(end[2] <= 1e-5, "block end {:e}", end[2]);
    assert!(end[3] <= 1e-5, "ballast end {:e}", end[3]);
    assert!(harm <= 1e-6, "harmonics {harm:e}");
    assert!(strobe <= 1e-6, "strobes {strobe:e}");
    assert!(
        res_uic <= res_base,
        "cycle 0 |res| uic {res_uic:e} > base {res_base:e}"
    );
    assert!(res_rel <= 6e-5, "cycle 0 |res|/del {res_rel:e}");
    assert!(
        del0.0 <= 2e-4,
        "cycle 0 Δdel/del {:e} on φ{}",
        del0.0,
        del0.1
    );
    assert!(e_steady <= 1e-5, "steady energy {e_steady:e}");
    assert!(lb.functional() && lu.functional(), "seg 1 logic");
    assert_eq!(ok_b, ok_u, "functional units");
    assert_eq!(regress, 0, "logic regressions");
    // used is dimensionless (volts / 0.03 V): 1e-5 is 0.3 µV on that margin
    assert!(dl[0] <= 1e-5, "logic Δused {:e}", dl[0]);
    assert!(dl[1..].iter().all(|x| *x <= 1e-6), "logic Δ volts {dl:?}");
    assert!(j.bank.max(j.block).max(j.ballast) <= 1e-6, "jump {j:?}");
    assert!(s_u.amp_ratio.max(s_u.deg_ratio) <= 3.0, "seam {s_u:?}");
    let (_, bad) = check(&ledger);
    assert!(bad.is_empty(), "ledger {bad:?}");
    if fresh {
        ngspice::assert_budget_kept();
    } else {
        let (_, bad) = ngspice::audit();
        assert!(bad.is_empty(), "ngspice audit: {bad:?}");
    }
}
