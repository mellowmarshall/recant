//! Issue #774 Gate 3c, Law (b): full 1,536-cycle closed-loop parity-mode run
//! (`c = 0 .. 1535`, seed 0) of the parity-mode controller
//! ([`recant_spice::bank_slow_parity_run`]) on a dedicated scratch store
//! (`RECANT_G3_STORE = /data/Dev/recant/scratch-g3-parity-1536/store`).
//!
//! All 62 segments before cycle 512 must be store hits (`refuse_below = 512`);
//! cycles `512 .. 1535` run 128 live 8-cycle segments. Telemetry and
//! `cycles-1536.tsv` are flushed after every segment, and all output files
//! (`cycles-1536.tsv`, `drives-1536.tsv`, `summary-1536.txt`) are written before
//! the final assertion.
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_symtree_g2_rule::{
    Outcome, bad, ballast_onset_excluded, held_by, integrity, seg_len, seg_seam, verdict,
};
use crate::bank_slow_block_symtree_g3::{
    DEFAULT_STORE, GATE2_STORE, GIB, SEED, coupled_ctx, dc_signs, dv0, rot_logic, store,
};
use crate::bank_slow_block_symtree_g3_go::{ETA_STEP1, STEP2_LOCK, Step2, step2_go};
use crate::bank_slow_parity_smoke::OUT as SMOKE_OUT;
use recant_spice::bank::Design;
use recant_spice::bank_ballast::FinBallast;
use recant_spice::bank_cosim_rot::LEG_8;
use recant_spice::bank_g3_pass2b::{self as pb, Reading, mean};
use recant_spice::bank_settle::guarded_pick;
use recant_spice::bank_slow::{Acc, Slow};
use recant_spice::bank_slow_block::{self as sb, Looped, phase_seed, worst};
use recant_spice::bank_slow_block_seg::{PhaseCycle, SEGMENT};
use recant_spice::bank_slow_cost::{self as cost, COST};
use recant_spice::bank_slow_parity::{HOLD_DB, M, MC, hold_acc};
use recant_spice::bank_slow_parity_run::{cycles_tsv, drives_tsv, plan, run, seam_flank};
use recant_spice::ngspice_budget::{Ledger, recording};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const OUT: &str = "/data/Dev/recant/scratch-g3-parity-1536";
const OUT_256: &str = "/data/Dev/recant/scratch-g3-parity-256";
const OUT_512: &str = "/data/Dev/recant/scratch-g3-parity-512";
const TOTAL: usize = 1536;
const REFUSE_BELOW: usize = 512;
const ETA_G2: (f64, f64) = (0.975, 0.986);
const CH_NAMES: [&str; 11] = [
    "dc", "c1", "s1", "c3", "s3", "c5", "s5", "c7", "s7", "c9", "s9",
];

fn vm_hwm_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|x| x.parse().ok())
        .unwrap_or(0)
}

fn say(s: &mut String, line: &str) {
    eprintln!("### {line}");
    s.push_str(line);
    s.push('\n');
    let _ = std::io::stderr().flush();
}

fn seg_line(d: &Design, g: &sb::SegRun, cycles: &[Vec<PhaseCycle>], fb: &FinBallast) -> String {
    let end = cycles[0].len();
    let band = cycles
        .iter()
        .map(|c| worst(d, &c[g.first..end]).band)
        .fold(0.0, f64::max);
    let lg = g.logic.as_ref();
    let units = lg.map_or(0, |x| x.units.iter().filter(|u| u.functional()).count());
    let n = lg.map_or(0, |x| x.units.len());
    let jump = g.jump.map_or("—".to_string(), |j| {
        format!("{:.3e}/{:.3e}/{:.3e}", j.bank, j.block, j.ballast)
    });
    let flank = if g.first < M { SEGMENT } else { LEG_8.cycles };
    let sm = seam_flank(d, cycles, g.first, flank).map_or("—".to_string(), |x| {
        let tag = if ballast_onset_excluded(Some(fb), flank, g.first) {
            " (FinBallast onset)"
        } else {
            ""
        };
        format!("{:.2}x/{:.2}x{tag}", x.amp_ratio, x.deg_ratio)
    });
    format!(
        "seg c{}..{}: cached {}, wall {:.1} s ({:.1} s/cycle), peak {:.3} GiB, .ic jump bank/block/ballast {jump} V, logic {units}/{n} used {:.4}, worst band {:.3} %, seam{flank} {sm}",
        g.first,
        end - 1,
        g.cached,
        g.meta.wall,
        g.meta.wall / (end - g.first) as f64,
        g.meta.peak as f64 / GIB,
        lg.map_or(f64::NAN, |x| x.used()),
        band * 100.0
    )
}

fn acc_vals(a: &Acc) -> [i64; 11] {
    let mut v = [0i64; 11];
    v[0] = a.dc;
    for (q, pair) in a.k.iter().take(5).enumerate() {
        (v[1 + 2 * q], v[2 + 2 * q]) = (pair[0], pair[1]);
    }
    v
}

/// Recompute the trailing `settle.window` (16-window) `hold_acc` sign summary
/// at the end of `TOTAL` cycles from `l.cycles`.
fn log_hold_diagnostics(d: &Design, l: &Looped, holds: &[(usize, usize)], s: &mut String) {
    let (settle, _) = guarded_pick(d);
    let nwin = TOTAL / M;
    let wlen = settle.window.min(nwin);
    let wstart = nwin - wlen;
    let max_sum = (settle.on * wlen as f64).floor() as usize;
    say(
        s,
        &format!(
            "held {:?}: {}/8 by c1023, {}/8 by c{}; stepper (updates held, ends) {:?}; guarded window={} on={:.3} (|Σs|<={max_sum}) HOLD_DB={HOLD_DB}",
            l.held,
            held_by(&l.held, 1023),
            held_by(&l.held, TOTAL - 1),
            TOTAL - 1,
            holds,
            settle.window,
            settle.on
        ),
    );
    for ph in 0..8 {
        let sd = phase_seed(SEED, ph);
        let mut sgn = vec![[0i64; 11]; wlen];
        for (idx, u) in (wstart..nwin).enumerate() {
            let mut a = Acc::default();
            for (c, pc) in l.cycles[ph]
                .iter()
                .enumerate()
                .take((u + 1) * M)
                .skip(u * M)
            {
                for (j, v) in pc.strobed.iter().enumerate() {
                    let dec = LOOP.decide(d, sd, c, j, *v);
                    LOOP.count(d, &mut a, c, j, dec);
                }
            }
            sgn[idx] = acc_vals(&hold_acc(&a)).map(i64::signum);
        }
        let sums: [i64; 11] = std::array::from_fn(|ch| (0..wlen).map(|u| sgn[u][ch]).sum());
        let nets = sums.map(|v| v.unsigned_abs() as f64 / wlen as f64);
        let max_net = nets.into_iter().fold(0.0, f64::max);
        let blocking: Vec<usize> = (0..11).filter(|&ch| nets[ch] > settle.on).collect();
        let pairs: Vec<String> = (0..11)
            .map(|ch| format!("{}={:+}", CH_NAMES[ch], sums[ch]))
            .collect();
        let b_str = if blocking.is_empty() {
            "none".to_string()
        } else {
            blocking
                .iter()
                .map(|&ch| format!("{}({:+}/{wlen}={:.3})", CH_NAMES[ch], sums[ch], nets[ch]))
                .collect::<Vec<_>>()
                .join(", ")
        };
        say(
            s,
            &format!(
                "hold_acc tail[{wstart}..{nwin}] φ{ph}: held={:?} (tail_ok={}, max_net={max_net:.3}), Σs[{wlen}] [{}], blocking: {b_str}",
                l.held[ph],
                max_net <= settle.on,
                pairs.join(" ")
            ),
        );
    }
}

/// 32-cycle chunk tables across `c0..511`, `c512..1023`, and `c1024..1535`.
fn log_chunk_tables(d: &Design, l: &Looped, rd: &[Vec<Reading>], s: &mut String) {
    type Quantity = (&'static str, fn(&Reading) -> f64);
    let q: [Quantity; 4] = [
        ("dV0", |x| x.dv0),
        ("H_odd", |x| x.h_odd),
        ("V_H", Reading::v_h),
        ("V_L", Reading::v_l),
    ];
    for span in [0..512, 512..1024, 1024..1536] {
        let mut t = format!(
            "#### chunks c{}..{}\n| rail | quantity |",
            span.start,
            span.end - 1
        );
        for c in span.clone().step_by(M) {
            let _ = write!(t, " c{c}..{} |", c + M - 1);
        }
        t.push_str("\n|---|---|");
        t.push_str(&"---|".repeat((span.end - span.start) / M));
        t.push('\n');
        for (ph, x) in rd.iter().enumerate() {
            for (name, f) in q {
                let _ = write!(t, "| φ{ph} | {name} mV |");
                for c in span.clone().step_by(M) {
                    let _ = write!(t, " {:+.4} |", mean(x[c..c + M].iter().map(f)) * 1e3);
                }
                t.push('\n');
            }
            let _ = write!(t, "| φ{ph} | band % |");
            for c in span.clone().step_by(M) {
                let _ = write!(
                    t,
                    " {:.3} |",
                    worst(d, &l.cycles[ph][c..c + M]).band * 100.0
                );
            }
            t.push('\n');
        }
        eprintln!("{t}");
        s.push_str(&t);
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools: 62 cached + 128 live 8-cycle ngspice segments (~33 h)"]
fn bank_slow_parity_1536() {
    let dir = store();
    let want_store = Path::new(OUT).join("store");
    assert_eq!(
        dir,
        want_store,
        "RECANT_G3_STORE must be {}",
        want_store.display()
    );
    for bad_dir in [
        PathBuf::from(DEFAULT_STORE),
        PathBuf::from(GATE2_STORE),
        Path::new(SMOKE_OUT).join("store"),
        Path::new(OUT_256).join("store"),
        Path::new(OUT_512).join("store"),
    ] {
        assert_ne!(
            dir, bad_dir,
            "RECANT_G3_STORE must never be a protected store"
        );
    }
    let seg_dir = dir.join("bank-slow-block-symtree-g3");
    assert!(
        seg_dir.is_dir(),
        "{}: seed from scratch-g3-parity-512/store first",
        seg_dir.display()
    );
    let out = Path::new(OUT);
    std::fs::create_dir_all(out).unwrap();
    let progress = out.join("segments-1536.txt");
    let _ = std::fs::remove_file(&progress);
    let ledger = Ledger::default();
    let cx = coupled_ctx();
    let mut cx8 = coupled_ctx();
    cx8.leg = Some(LEG_8);
    let d = &cx.design;
    let (p, fb, (p1, p2)) = crate::bank_slow_block_symtree_g3b::exact_plant(&cx, &ledger);
    let steps = LAW.steps(&LOOP, d, cx.stage.tau, &sb::BLOCK);
    eprintln!("### plan: {:?}", plan(TOTAL).unwrap());
    let r = recording(&ledger, || {
        run(
            &p,
            &cx8,
            (&LOOP, &steps),
            (TOTAL, SEED, REFUSE_BELOW),
            &seg_dir,
            |g, cycles| {
                let line = seg_line(d, g, cycles, &fb);
                eprintln!("### {line}");
                let _ = std::io::stderr().flush();
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&progress)
                {
                    let _ = writeln!(f, "{line}");
                }
                let _ = std::fs::write(out.join("cycles-1536.tsv"), cycles_tsv(d, cycles));
            },
        )
    })
    .unwrap();
    let l = &r.looped;
    std::fs::write(out.join("cycles-1536.tsv"), cycles_tsv(d, &l.cycles)).unwrap();
    std::fs::write(out.join("drives-1536.tsv"), drives_tsv(&r.log, steps.0)).unwrap();
    let mut s = String::new();

    // (a) segment telemetry
    for (i, g) in l.segments.iter().enumerate() {
        let end = (g.first + seg_len(l, i)).min(TOTAL);
        let cut: Vec<Vec<PhaseCycle>> = l.cycles.iter().map(|c| c[..end].to_vec()).collect();
        say(&mut s, &seg_line(d, g, &cut, &fb));
    }
    let live: Vec<(usize, &sb::SegRun)> = l
        .segments
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.cached)
        .collect();
    let wall: f64 = live.iter().map(|(_, g)| g.meta.wall).sum();
    let live_cycles: usize = live.iter().map(|(i, _)| seg_len(l, *i)).sum();
    let peak_all = l.segments.iter().map(|g| g.meta.peak).max().unwrap_or(0) as f64 / GIB;
    let peak_live = live.iter().map(|(_, g)| g.meta.peak).max().unwrap_or(0) as f64 / GIB;
    let prefix_cached = l
        .segments
        .iter()
        .filter(|g| g.first < REFUSE_BELOW && g.cached)
        .count();
    say(
        &mut s,
        &format!(
            "segments {} ({} cached [{} in c0..{}], {} live), live wall {wall:.1} s ({:.2} h), mean {:.1} s/cycle, peak ngspice {peak_all:.3} GiB (live {peak_live:.3} GiB), test VmHWM {:.3} GiB",
            l.segments.len(),
            l.segments.len() - live.len(),
            prefix_cached,
            REFUSE_BELOW - 1,
            live.len(),
            wall / 3600.0,
            wall / live_cycles.max(1) as f64,
            vm_hwm_kib() as f64 / (1u64 << 20) as f64
        ),
    );

    // (b) shipping Integrity + all non-window seams
    let ig = integrity(d, l, (&fb, TOTAL), &ledger);
    let rot = rot_logic(l);
    let logic = ig.logic && rot && p1.logic && p2.logic;
    let (fails, dropped) = ig.parity_fails(&r, TOTAL, logic);
    let used = l
        .segments
        .iter()
        .filter_map(|g| g.logic.as_ref().map(|x| x.used()))
        .fold(0.0, f64::max);
    let min_ok = l
        .segments
        .iter()
        .filter_map(|g| {
            g.logic.as_ref().map(|x| {
                (
                    x.units.iter().filter(|u| u.functional()).count(),
                    x.units.len(),
                )
            })
        })
        .fold((usize::MAX, 0usize), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    let mut worst_nonwin = (0.0f64, 0usize, false);
    for (i, g) in l.segments.iter().enumerate().skip(1) {
        if let Some((flank, x)) = seg_seam(d, l, i) {
            let is_win = g.first.is_multiple_of(M);
            let is_bal = ballast_onset_excluded(Some(&fb), flank, g.first);
            let ratio = x.amp_ratio.max(x.deg_ratio);
            if !is_win && ratio > worst_nonwin.0 {
                worst_nonwin = (ratio, g.first, is_bal);
            }
            let tag = if is_win {
                " (window)".to_string()
            } else if is_bal {
                format!(
                    " (FinBallast onset, toggles={})",
                    fb.toggles(g.first as i64)
                )
            } else {
                String::new()
            };
            say(
                &mut s,
                &format!(
                    "seam{flank} c{}{tag}: amp {:.2}x ({:.3e}/{:.3e}), deg {:.2}x ({:.4}°/{:.4}°)",
                    g.first, x.amp_ratio, x.amp.0, x.amp.1, x.deg_ratio, x.deg.0, x.deg.1
                ),
            );
        }
    }
    say(
        &mut s,
        &format!(
            "integrity: res {:.3e}, worst .ic jump {:.3e} V, worst judged passive seam {:.2}x (<= 3.0x), worst ALL non-window seam {:.2}x at c{} (ballast_onset={}), logic {logic} (units {}/{}, table {}, 4 slices {rot}, Pass 1/2 {}/{}), peak used {used:.4}, {} failures (dropped whole's 1/32: {dropped}) {:?}",
            ig.res,
            ig.jump,
            ig.seams,
            worst_nonwin.0,
            worst_nonwin.1,
            worst_nonwin.2,
            min_ok.0,
            min_ok.1,
            ig.logic,
            p1.logic,
            p2.logic,
            fails.len(),
            fails
        ),
    );

    // (c) hold diagnostics at c1535
    log_hold_diagnostics(d, l, &r.holds, &mut s);

    // (d) energy η: standard sb::energy (actual updates & LOOP cadence) + realized 4x-step η
    let updates: usize = l.drives.iter().map(|x| x.len() - 1).sum();
    let updates_loop: usize = 8 * (TOTAL / M);
    let e = sb::energy(d, (&LOOP, &COST), &l.cycles, updates);
    let e_loop = sb::energy(d, (&LOOP, &COST), &l.cycles, updates_loop);
    let n_pc = (l.cycles.len() * TOTAL) as f64;
    let eta_4x_lo = cost::eta(d, &e.open, e.total.0 / n_pc);
    let eta_4x_hi = cost::eta(d, &e.open, e.total.1 / n_pc);
    let e_mc = sb::energy(d, (&Slow { m: MC, ..LOOP }, &COST), &l.cycles, updates);
    say(
        &mut s,
        &format!(
            "η sb::energy(LOOP, actual {updates} updates): high {:.5}/{:.5}, low {:.5}/{:.5}, total {:.2}/{:.2} pJ (Gate 2/3 {}/{}, Step 1 {}/{})",
            e.eta[1][0],
            e.eta[1][1],
            e.eta[0][0],
            e.eta[0][1],
            e.total.0 * 1e12,
            e.total.1 * 1e12,
            ETA_G2.0,
            ETA_G2.1,
            ETA_STEP1.0,
            ETA_STEP1.1
        ),
    );
    say(
        &mut s,
        &format!(
            "η 4x-step realized ({updates} updates / {TOTAL} cyc): high {:.5}/{:.5}, low {:.5}/{:.5} | asymptotic MC={MC} high {:.5}/{:.5}, low {:.5}/{:.5}",
            eta_4x_hi[0],
            eta_4x_hi[1],
            eta_4x_lo[0],
            eta_4x_lo[1],
            e_mc.eta[1][0],
            e_mc.eta[1][1],
            e_mc.eta[0][0],
            e_mc.eta[0][1]
        ),
    );
    say(
        &mut s,
        &format!(
            "η LOOP-cadence ({updates_loop} updates): high {:.5}/{:.5}, low {:.5}/{:.5}, total {:.2}/{:.2} pJ | high-bar pass: LOOP {}/{} (Step1 {}/{}), 4x-real {}/{} (Step1 {}/{})",
            e_loop.eta[1][0],
            e_loop.eta[1][1],
            e_loop.eta[0][0],
            e_loop.eta[0][1],
            e_loop.total.0 * 1e12,
            e_loop.total.1 * 1e12,
            e.eta[1][0] >= ETA_G2.0,
            e.eta[1][1] >= ETA_G2.1,
            e.eta[1][0] >= ETA_STEP1.0,
            e.eta[1][1] >= ETA_STEP1.1,
            eta_4x_hi[0] >= ETA_G2.0,
            eta_4x_hi[1] >= ETA_G2.1,
            eta_4x_hi[0] >= ETA_STEP1.0,
            eta_4x_hi[1] >= ETA_STEP1.1
        ),
    );

    // (e) 32-cycle chunk tables, plain lock windows, derived-margin exits
    let none = vec![recant_spice::bank::Cx::default(); 10];
    let rd: Vec<Vec<Reading>> = l
        .cycles
        .iter()
        .map(|c| c.iter().map(|y| pb::reading(d, &y.co.v, &none)).collect())
        .collect();
    log_chunk_tables(d, l, &rd, &mut s);
    let mut plain = Vec::new();
    for w in [
        128..256,
        256..512,
        512..1024,
        1024..1536,
        1280..1536,
        1408..1536,
        1472..1536,
    ] {
        let m: Vec<f64> = (0..8)
            .map(|ph| mean(rd[ph][w.clone()].iter().map(|x| x.dv0)))
            .collect();
        let over: Vec<usize> = (0..8).filter(|ph| m[*ph].abs() > STEP2_LOCK).collect();
        say(
            &mut s,
            &format!(
                "plain lock c{}..{}: mean dV0 mV {:?}, {}/8 within 0.15{}",
                w.start,
                w.end - 1,
                m.iter()
                    .map(|v| (v * 1e7).round() / 1e4)
                    .collect::<Vec<_>>(),
                8 - over.len(),
                if over.is_empty() {
                    String::new()
                } else {
                    format!(", over: {over:?}")
                }
            ),
        );
        plain.push(over.is_empty());
    }
    let ex_0_512 = sb::exits(d, &l.cycles, 0..512, true);
    let ex_512_1024 = sb::exits(d, &l.cycles, 512..1024, true);
    let ex_1024_1536 = sb::exits(d, &l.cycles, 1024..1536, true);
    let ex_1280_1536 = sb::exits(d, &l.cycles, 1280..1536, true);
    for (label, ex) in [
        ("c0..511", &ex_0_512),
        ("c512..1023", &ex_512_1024),
        ("c1024..1535", &ex_1024_1536),
        ("c1280..1535", &ex_1280_1536),
    ] {
        say(
            &mut s,
            &format!(
                "derived-margin exits {label}: exits {} ({} out), bad={}, per-rail exits {:?}, out {:?}",
                ex.total(),
                ex.total_out(),
                bad(ex),
                ex.exits,
                ex.out
            ),
        );
    }

    // (f) Step 2 prefix check + official Gate 3c Law (b) c1536 Verdict (both LOOP and 4x-step realized η)
    let s2_prefix = Step2 {
        dv0: l.cycles.iter().map(|c| dv0(d, &c[..256])).collect(),
        dc: dc_signs(d, l),
        logic,
        fails: Vec::new(),
    };
    let f_prefix = step2_go(&s2_prefix);
    let out_loop = Outcome {
        cycles: TOTAL,
        held: l.held.clone(),
        exits: (bad(&ex_1024_1536), bad(&ex_1280_1536), 0),
        logic,
        eta: (e.eta[1][0], e.eta[1][1]),
        integrity: fails.is_empty(),
    };
    let out_4x = Outcome {
        eta: (eta_4x_hi[0], eta_4x_hi[1]),
        ..out_loop.clone()
    };
    let v_loop = verdict(&out_loop);
    let v_4x = verdict(&out_4x);
    say(
        &mut s,
        &format!(
            "plain lock (128..255 / 256..511 / 512..1023 / 1024..1535 / 1280..1535 / 1408..1535 / 1472..1535): {plain:?}"
        ),
    );
    say(
        &mut s,
        &format!(
            "c0..255 prefix step2_go: {}",
            if f_prefix.is_empty() {
                "GO".to_string()
            } else {
                format!("NO-GO: {}", f_prefix.join("; "))
            }
        ),
    );
    say(
        &mut s,
        &format!(
            "GATE 3c LAW (b) c1536 VERDICT (LOOP η): {v_loop} | (4x-real η): {v_4x} (held by 1023: {}/8, by 1535: {}/8, departures 1024..1535 {}, 1280..1535 {}, logic {logic}, integrity {} fails)",
            held_by(&l.held, 1023),
            held_by(&l.held, 1535),
            bad(&ex_1024_1536),
            bad(&ex_1280_1536),
            fails.len()
        ),
    );
    std::fs::write(out.join("summary-1536.txt"), &s).unwrap();
    let mut all_fails = f_prefix;
    all_fails.extend(fails);
    assert!(
        all_fails.is_empty(),
        "integrity/prefix failures:\n{}",
        all_fails.join("\n")
    );
}

/// The recorded Gate 3c Law (b) `c1536` run (README, issue #774): 8/8
/// rails held from cycle 511, `0` departures on `c1024..1535` and
/// `c1280..1535`, logic and integrity clean, and the high-loop η over the
/// bar on both the LOOP cadence and the realized 4x step give CRITERION 3
/// PRIMARY PASS.
#[test]
fn gate3c_law_b_c1536_recorded_outcome_is_criterion_3_primary_pass() {
    let loop_eta = Outcome {
        cycles: TOTAL,
        held: vec![Some(511); 8],
        exits: (0, 0, 0),
        logic: true,
        eta: (0.98267, 0.98791),
        integrity: true,
    };
    let real_4x = Outcome {
        eta: (0.98192, 0.98717),
        ..loop_eta.clone()
    };
    assert_eq!(held_by(&loop_eta.held, 1023), 8);
    assert_eq!(held_by(&loop_eta.held, TOTAL - 1), 8);
    for o in [&loop_eta, &real_4x] {
        assert!(o.eta.0 >= ETA_G2.0 && o.eta.1 >= ETA_G2.1);
        assert!(o.eta.0 >= ETA_STEP1.0 && o.eta.1 >= ETA_STEP1.1);
        assert_eq!(verdict(o), "CRITERION 3 PRIMARY PASS");
    }
}
