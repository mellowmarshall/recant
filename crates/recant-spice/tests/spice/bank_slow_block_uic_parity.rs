//! Real-SPICE parity checks for complete-OP `.ic` + `tran ... uic` restarts
//! (issue #803; `src/bank_slow_block_uic.rs`):
//! - 16-cycle trapped + calibrated-ballast 8-phase parity (`seg1` + chained
//!   `seg2`) against a cached store (`RECANT_SLOW_BLOCK_STORE`).
//! - 2-cycle real ASAP7 BSIM-CMG `SymTree` 2LAL restart through
//!   [`recant_spice::lal2_chain_logic::check_logic`] verifying zero logic
//!   regressions when `tran ... uic` starts at `t = 1e-16 s`.

use crate::bank_slow_block::{setup, store};
use crate::slow_block_fixtures::{CM, LAW, LOOP};
use recant_spice::asap7::{self, Case, Flavor};
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_ballast_cal as cal;
use recant_spice::bank_ballast_deck as bbd;
use recant_spice::bank_card_key::{bench_fingerprint, model_text};
use recant_spice::bank_cosim::{self as bc, Pattern, timing};
use recant_spice::bank_cosim_coupled::{cosim_tmax, coupled_deck};
use recant_spice::bank_even as be;
use recant_spice::bank_slow::Slow;
use recant_spice::bank_slow_block::{self as sb, Plant, seam};
use recant_spice::bank_slow_block_logic as sbl;
use recant_spice::bank_slow_block_seg::{self as seg, KeySpec, SEGMENT};
use recant_spice::bank_slow_block_uic::{self as uic, MAX_OP_DRIFT, UIC_TSTEP};
use recant_spice::clocks::TICKS;
use recant_spice::devices::{Device, Pair};
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_logic::check_logic;
use recant_spice::lal2_chain_run as cr;
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice;
use recant_spice::ngspice_budget::Ledger;
use recant_spice::s2lal_tran::{Run, steered_threads, steered_uic};
use std::collections::BTreeSet;
use std::path::Path;

/// Read the `e <node> <val>` end-state lines from a stored segment file.
pub(crate) fn parse_end_state(path: &Path) -> Vec<(String, f64)> {
    let text = std::fs::read_to_string(path).unwrap();
    text.lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            (w.next()? == "e").then_some(())?;
            let n = w.next()?.to_string();
            let v: f64 = w.next()?.parse().ok()?;
            Some((n, v))
        })
        .collect()
}

/// Full 16-cycle real-SPICE validation of `uic_complete` against a cached
/// trapped + calibrated-ballast 8-phase store (`RECANT_SLOW_BLOCK_STORE`):
/// proves `fbc32`/`32` and `fbc48`/`48` produce byte-identical `seg1` decks
/// and keys, checks `seg0` & `seg1` cache hits, `seg1` end-state / harmonic /
/// strobe / energy parity, `seg1` & chained `seg2` jumps and passive seams,
/// and `audit()`.
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn uic_complete_matches_cached_ballast_cal_seg1_and_chains_seg2() {
    let ledger = Ledger::default();
    let (mut cx, blocks) = setup(&ledger);
    cx.design = be::with_traps(&cx.design, CM);
    let nmos = cx.bench.setup.pair.nmos.clone();
    let fb48 = FinBallast::new(&bb::trace(), 48, &cx.stage, (&nmos, cx.timing.vdd)).unwrap();
    let (cal_v, cal_cached) = cal::measure(&cx, &fb48, &store().join("bank-ballast-cal")).unwrap();
    assert!(cal_cached, "expected cached ballast calibration");
    let fbc48 = fb48.with_cal(cal_v.clone());
    let fb32 = FinBallast::new(&bb::trace(), 32, &cx.stage, (&nmos, cx.timing.vdd)).unwrap();
    let fbc32 = fb32.with_cal(cal_v);

    let dir = store().join("bank-slow-block-ballast-cal");
    let mut p_base = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    p_base.ballast = Some(fbc32.clone());
    let base = sb::run(&p_base, (&LOOP, &LAW), (32, 0x729), &dir).unwrap();
    assert!(base.segments[0].cached, "baseline seg0 must be cached");
    assert!(base.segments[1].cached, "baseline seg1 must be cached");

    // derive exact seg0 and seg1 paths via seg::key_with and prove fbc32/32 == fbc48/48
    let (d, t, b) = (&cx.design, &cx.timing, &cx.bench);
    let model = model_text(b.tools()).unwrap();
    let bench = bench_fingerprint(&b.setup, b.tg.shift);
    let steps = cx.cosim_steps.unwrap_or(bc::STEPS);
    let tmax = cosim_tmax(t.cycle(), cx.tmax(t), cx.cosim_steps);
    let red32 = fbc32.rails(d, &p_base.rails).unwrap();
    let red48 = fbc48.rails(d, &p_base.rails).unwrap();
    let build_own =
        |fb: &FinBallast, rails: &[recant_spice::bank_cosim_coupled::Banked], first, total| {
            let mut ch = seg::chain(Pattern::Random, cx.balanced, (first, SEGMENT, total)).unwrap();
            cx.apply_cells(&mut ch);
            let body = cx.body(&ch, t);
            let own = coupled_deck(&body, d, t, rails).unwrap();
            bbd::patch(&own, (d, t), rails, fb, (first, SEGMENT))
        };
    let key_for = |deck: &str, first, uic_flag| {
        seg::key_with(
            &KeySpec {
                pattern: Pattern::Random,
                deck,
                steps,
                tmax,
                timing: t,
                first,
                cond: cx.cond,
                bench,
                model: &model,
                uic: uic_flag,
            },
            cx.check_logic,
        )
        .unwrap()
    };
    let seg0_deck = build_own(&fbc32, &red32, 0, 32);
    assert_eq!(seg0_deck, build_own(&fbc48, &red48, 0, 48));
    let seg0_path = dir.join(format!("{}.txt", key_for(&seg0_deck, 0, false)));
    let seg0_end = parse_end_state(&seg0_path);
    let seg1_own32 = build_own(&fbc32, &red32, SEGMENT, 32);
    let seg1_own48 = build_own(&fbc48, &red48, SEGMENT, 48);
    assert_eq!(seg1_own32, seg1_own48, "seg1 pre-restart deck must match");
    let seg1_text = format!(
        "{}{}",
        seg::restart(&seg1_own48, &seg0_end),
        bbd::meter_ic(&red48)
    );
    let base_seg1_path = dir.join(format!("{}.txt", key_for(&seg1_text, SEGMENT, false)));
    let uic_seg1_path = dir.join(format!("{}.txt", key_for(&seg1_text, SEGMENT, true)));
    assert!(
        base_seg1_path.exists(),
        "missing {}",
        base_seg1_path.display()
    );
    assert_ne!(base_seg1_path, uic_seg1_path);

    cx.uic_restart = true;
    let mut p_uic = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    p_uic.ballast = Some(fbc48.clone());
    let loop48 = Slow { m: 48, ..LOOP };
    let uic_r = sb::run_progress(&p_uic, (&loop48, &LAW), (48, 0x729), &dir, |x| {
        eprintln!(
            "### uic seg {} ({}..{}): wall {:.1} s, cached {}, peak {:.3} GiB, pts {}, jump {:?}",
            x.index,
            x.cycles.start,
            x.cycles.end,
            x.seg.meta.wall,
            x.seg.cached,
            x.seg.meta.peak as f64 / f64::from(1 << 30),
            x.seg.meta.points,
            x.seg.jump.map(|j| (j.bank, j.block, j.ballast))
        );
    })
    .unwrap();
    assert!(uic_r.segments[0].cached, "uic seg0 must stay cached");
    assert!(
        uic_seg1_path.exists(),
        "missing {}",
        uic_seg1_path.display()
    );
    let ran_fresh = !uic_r.segments[1].cached || !uic_r.segments[2].cached;

    let bank_names: BTreeSet<String> = seg::bank_states(d, &red48).into_iter().collect();
    let bal_names: BTreeSet<String> = bbd::ballast_states(&red48, &fbc48).into_iter().collect();
    let base_end = parse_end_state(&base_seg1_path);
    let uic_end = parse_end_state(&uic_seg1_path);
    assert_eq!(base_end.len(), uic_end.len());
    let (mut max_bank, mut max_block, mut max_bal) = (0.0_f64, 0.0_f64, 0.0_f64);
    for ((n1, v1), (n2, v2)) in base_end.iter().zip(&uic_end) {
        assert_eq!(n1, n2);
        let diff = (v1 - v2).abs();
        if bank_names.contains(n1) {
            max_bank = max_bank.max(diff);
        } else if bal_names.contains(n1) {
            max_bal = max_bal.max(diff);
        } else {
            max_block = max_block.max(diff);
        }
    }

    let (mut max_harm, mut max_strobe) = (0.0_f64, 0.0_f64);
    let (mut max_erel_c0, mut max_erel_steady) = (0.0_f64, 0.0_f64);
    for ph in 0..TICKS {
        let (a0, b0) = (&base.cycles[ph][SEGMENT], &uic_r.cycles[ph][SEGMENT]);
        assert!(
            b0.co.residual().abs() <= a0.co.residual().abs(),
            "φ{ph} cycle 0 residual regressed: base {:e} vs uic {:e}",
            a0.co.residual(),
            b0.co.residual()
        );
        for c in SEGMENT..2 * SEGMENT {
            let (a, b) = (&base.cycles[ph][c], &uic_r.cycles[ph][c]);
            for (ha, hb) in a.co.v.iter().zip(&b.co.v) {
                max_harm = max_harm.max((*ha - *hb).abs());
            }
            for (sa, sbv) in a.strobed.iter().zip(&b.strobed) {
                max_strobe = max_strobe.max((sa - sbv).abs());
            }
            let del = a.co.delivered.abs().max(1e-18);
            let erel = [
                (a.co.delivered, b.co.delivered),
                (a.co.recovered, b.co.recovered),
                (a.co.res, b.co.res),
                (a.co.sustained, b.co.sustained),
                (
                    base.ballast[ph][c].delivered,
                    uic_r.ballast[ph][c].delivered,
                ),
                (
                    base.ballast[ph][c].recovered,
                    uic_r.ballast[ph][c].recovered,
                ),
                (base.ballast[ph][c].gate, uic_r.ballast[ph][c].gate),
                (base.ballast[ph][c].gate_net, uic_r.ballast[ph][c].gate_net),
            ]
            .into_iter()
            .map(|(ea, eb)| (ea - eb).abs() / del)
            .fold(0.0_f64, f64::max);
            if c == SEGMENT {
                max_erel_c0 = max_erel_c0.max(erel);
            } else {
                max_erel_steady = max_erel_steady.max(erel);
            }
        }
    }

    let j1 = uic_r.segments[1].jump.unwrap();
    let j2 = uic_r.segments[2].jump.unwrap();
    let s1 = seam(d, &uic_r.cycles, SEGMENT).unwrap();
    let s2 = seam(d, &uic_r.cycles, 2 * SEGMENT).unwrap();
    eprintln!(
        "### UIC 16-CYCLE PARITY SUMMARY:\n\
         - end bank max|Δ|          = {max_bank:.3e} V (bar <= 1e-6)\n\
         - end block max|Δ|         = {max_block:.3e} V (bar <= 1e-5)\n\
         - end ballast max|Δ|       = {max_bal:.3e} V (bar <= 1e-5)\n\
         - harmonics max|Δ|         = {max_harm:.3e} V (bar <= 1e-6)\n\
         - strobes max|Δ|           = {max_strobe:.3e} V (bar <= 1e-6)\n\
         - energy c0 max|Δ|/del     = {max_erel_c0:.3e} (bar <= 1e-4, |res| <= base)\n\
         - energy c1..15 max|Δ|/del = {max_erel_steady:.3e} (bar <= 1e-5)\n\
         - seg1 jump                = bank {:.3e}, block {:.3e}, ballast {:.3e} V\n\
         - seg2 jump                = bank {:.3e}, block {:.3e}, ballast {:.3e} V\n\
         - seg1 passive seam        = amp {:.2}x, deg {:.2}x (bar <= 3.0)\n\
         - seg2 passive seam        = amp {:.2}x, deg {:.2}x (bar <= 3.0)\n\
         - wall: base seg1 {:.1} s vs uic seg1 {:.1} s ({:.2}x), uic seg2 {:.1} s",
        j1.bank,
        j1.block,
        j1.ballast,
        j2.bank,
        j2.block,
        j2.ballast,
        s1.amp_ratio,
        s1.deg_ratio,
        s2.amp_ratio,
        s2.deg_ratio,
        base.segments[1].meta.wall,
        uic_r.segments[1].meta.wall,
        base.segments[1].meta.wall / uic_r.segments[1].meta.wall,
        uic_r.segments[2].meta.wall
    );
    assert!(max_bank <= 1e-6, "bank end diff {max_bank:e}");
    assert!(max_block <= 1e-5, "block end diff {max_block:e}");
    assert!(max_bal <= 1e-5, "ballast end diff {max_bal:e}");
    assert!(max_harm <= 1e-6, "harmonic diff {max_harm:e}");
    assert!(max_strobe <= 1e-6, "strobe diff {max_strobe:e}");
    assert!(
        max_erel_c0 <= 1e-4,
        "cycle 0 energy rel diff {max_erel_c0:e}"
    );
    assert!(
        max_erel_steady <= 1e-5,
        "steady energy rel diff {max_erel_steady:e}"
    );
    assert!(
        j1.bank.max(j1.block).max(j1.ballast) <= 1e-6,
        "seg1 jump {j1:?}"
    );
    assert!(
        j2.bank.max(j2.block).max(j2.ballast) <= 1e-6,
        "seg2 jump {j2:?}"
    );
    assert!(s1.amp_ratio.max(s1.deg_ratio) <= 3.0, "seg1 seam {s1:?}");
    assert!(s2.amp_ratio.max(s2.deg_ratio) <= 3.0, "seg2 seam {s2:?}");
    if ran_fresh {
        ngspice::assert_budget_kept();
    } else {
        let (_, bad) = ngspice::audit();
        assert!(bad.is_empty(), "ngspice audit: {bad:?}");
    }
}

/// Real ASAP7 BSIM-CMG 2-cycle `SymTree` 2LAL restart through
/// `lal2_chain_logic::check_logic(..., 0..2)`: proves `uic_complete` with its
/// `t = 1e-16 s` first row produces zero logic regressions across all 9 stage
/// units / 18 stage wires (`start`, `swing`, `track`, `rule`, `used`,
/// `functional`).
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn uic_complete_matches_baseline_symtree_check_logic() {
    let cal = Case::load(&asap7::tools_dir(), Flavor::Sram, "TT")
        .unwrap()
        .tools((0.0, 0.0))
        .unwrap();
    let tools = &cal.tools;
    let pair = Pair {
        nmos: Device {
            model: "nmos_sram".into(),
            l: 2.1e-8,
            nfin: 1,
        },
        pmos: Device {
            model: "pmos_sram".into(),
            l: 2.1e-8,
            nfin: 1,
        },
    };
    let t = timing(&px::PICKS[0]);
    let w = wiring(Quantile::Median).unwrap();
    let build = |first| {
        let mut ch = seg::chain(Pattern::Random, false, (first, 2, 4)).unwrap();
        ch.symtree = true;
        ch.check().unwrap();
        let body = cr::deck(&ch, &pair, &t, Some(&w));
        (ch, body)
    };
    let (_ch0, body0) = build(0);
    let (ch1, body1) = build(2);
    let names = seg::block_states(&body0);
    assert_eq!(names, seg::block_states(&body1));
    let rails: [&str; TICKS] = ["ph0", "ph1", "ph2", "ph3", "ph4", "ph5", "ph6", "ph7"];
    let mut cols = vec!["time".to_string()];
    cols.extend(rails.iter().map(|r| format!("v({r})")));
    cols.extend(sbl::logic_cols(&ch1));
    let kept: Vec<String> = names.iter().map(|n| format!("v({n})")).collect();
    let steer = seg::prints(&names);
    let r = Run {
        title: "uic 803 symtree check_logic",
        temp: 25.0,
        vdd: t.vdd,
        tstop: 2.0 * t.cycle(),
        tmax: cr::tmax(&t),
        saved: Some(&kept),
    };
    let est = 512 << 20;
    let (base_tab, uic_tab, jump, drift) = ngspice::sized(est, || {
        let (_, out0) = steered_threads(tools, &r, 4, &body0, ("", &steer), &cols)?;
        let (_, st) = seg::read_prints(&out0, &names)?;
        let restarted = seg::restart(&body1, &st);
        let (tb, _) = steered_threads(tools, &r, 4, &restarted, ("", &steer), &cols)?;
        let (full, drift) = uic::complete_deck(tools, &r, 4, &restarted, &st)?;
        let (tu, out_u) = steered_uic(tools, &r, (4, UIC_TSTEP), &full, ("", &steer), &cols)?;
        let (u_start, _) = seg::read_prints(&out_u, &names)?;
        let jump = st
            .iter()
            .zip(&u_start)
            .map(|((_, a), (_, b))| (a - b).abs())
            .fold(0.0_f64, f64::max);
        Ok::<_, String>((tb, tu, jump, drift))
    })
    .unwrap();

    assert!(drift <= MAX_OP_DRIFT, "OP drift {drift:e}");
    assert!(jump <= 1e-6, "uic logic restart jump {jump:e} V");
    let lb = check_logic(&base_tab, &t, &t, &ch1, &rails, 0..2).unwrap();
    let lu = check_logic(&uic_tab, &t, &t, &ch1, &rails, 0..2).unwrap();
    assert!(lb.functional(), "baseline logic failed: {lb:?}");
    assert!(lu.functional(), "uic logic failed: {lu:?}");
    assert_eq!(lb.units.len(), lu.units.len());
    let (mut ds, mut dsw, mut dtr, mut dr, mut du) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (a, b) in lb.units.iter().zip(&lu.units) {
        assert_eq!(a.name, b.name);
        ds = ds.max((a.start - b.start).abs());
        dsw = dsw.max((a.swing - b.swing).abs());
        dtr = dtr.max((a.track - b.track).abs());
        dr = dr.max((a.rule - b.rule).abs());
        du = du.max((a.used() - b.used()).abs());
    }
    eprintln!(
        "### SYMTREE CHECK_LOGIC PARITY ({} units): functional {}/{}, used {:.4}/{:.4}, \
         max|Δ| start={ds:.3e} swing={dsw:.3e} track={dtr:.3e} rule={dr:.3e} used={du:.3e}, \
         OP drift={drift:.3e} V, jump={jump:.3e} V",
        lb.units.len(),
        lb.functional(),
        lu.functional(),
        lb.used(),
        lu.used()
    );
    assert!(ds <= 1e-6, "start diff {ds:e}");
    assert!(dsw <= 1e-6, "swing diff {dsw:e}");
    assert!(dtr <= 1e-6, "track diff {dtr:e}");
    assert!(dr <= 1e-6, "rule diff {dr:e}");
    assert!(du <= 1e-6, "used diff {du:e}");
    ngspice::assert_budget_kept();
}
