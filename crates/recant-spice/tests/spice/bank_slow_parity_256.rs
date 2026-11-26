//! Issue #774 Gate 3c, Law (b): the full 256-cycle closed-loop Step 2 run
//! (`c = 0 .. 255`, seed 0) of the parity-mode controller
//! ([`recant_spice::bank_slow_parity_run`]) on a scratch store
//! (`RECANT_G3_STORE`, never Gate 3's original or the smoke store). The
//! segments before cycle 64 must be store hits (the smoke run's). Every
//! finished segment is in the store at once; its telemetry goes to
//! [`OUT`] as it ends.
//!
//! The verdict is Gate 3c Step 2's rule unchanged ([`step2_go`], with
//! Gate 2's [`integrity`] and Gate 3's logic terms, as `gate3_run`). One
//! term is the parity mode's own: `whole` counts one update per 32
//! cycles, the parity mode has a window and three common steps per 32
//! cycles from `c = 32`, so that one failure is replaced by the parity
//! mode's count. The 8-cycle-flank seams of the smoke check are not
//! judged (`c = 48` is a scheduled `FinBallast` onset, also in Step 2);
//! the 16-cycle-flank seams (`bank_slow_block::seam`) are logged at every
//! restart and judged at `<= 3×` on the non-window restarts, as Step 2.
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_symtree_g2_rule::{held_by, integrity};
use crate::bank_slow_block_symtree_g3::{
    DEFAULT_STORE, GIB, SEED, coupled_ctx, dc_signs, dv0, rot_logic, store,
};
use crate::bank_slow_block_symtree_g3_go::{ETA_STEP1, STEP2_LOCK, Step2, step2_go};
use crate::bank_slow_parity_smoke::{OUT as SMOKE_OUT, mean};
use recant_spice::bank_cosim_rot::LEG_8;
use recant_spice::bank_g3_pass2b::{self as pb, Reading};
use recant_spice::bank_slow_block::{self as sb, seam, worst};
use recant_spice::bank_slow_block_seg::{PhaseCycle, SEGMENT};
use recant_spice::bank_slow_cost::COST;
use recant_spice::bank_slow_parity::{M, MC};
use recant_spice::bank_slow_parity_run::{cycles_tsv, drives_tsv, plan, run};
use recant_spice::ngspice_budget::{Ledger, recording};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const OUT: &str = "/data/Dev/recant/scratch-g3-parity-256";
const TOTAL: usize = 256;

fn vm_hwm_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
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

/// One segment's telemetry line (`cycles`: every cycle so far).
fn seg_line(d: &recant_spice::bank::Design, g: &sb::SegRun, cycles: &[Vec<PhaseCycle>]) -> String {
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
    let s16 = seam(d, cycles, g.first).map_or("—".to_string(), |x| {
        format!("{:.2}x/{:.2}x", x.amp_ratio, x.deg_ratio)
    });
    format!(
        "seg c{}..{}: cached {}, wall {:.1} s ({:.1} s/cycle), peak {:.3} GiB, .ic jump bank/block/ballast {jump} V, logic {units}/{n} used {:.4}, worst band {:.3} %, seam16 {s16}",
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

#[test]
#[ignore = "needs the ASAP7 SPICE tools: 24 live 8-cycle ngspice segments (~6 h)"]
fn bank_slow_parity_256() {
    let dir = store();
    for bad in [
        PathBuf::from(DEFAULT_STORE),
        Path::new(SMOKE_OUT).join("store"),
    ] {
        assert_ne!(dir, bad, "RECANT_G3_STORE must be this run's own store");
    }
    let seg_dir = dir.join("bank-slow-block-symtree-g3");
    assert!(
        seg_dir.is_dir(),
        "{}: copy the smoke store first",
        seg_dir.display()
    );
    let out = Path::new(OUT);
    std::fs::create_dir_all(out).unwrap();
    let progress = out.join("segments-256.txt");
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
            (TOTAL, SEED, 64),
            &seg_dir,
            |g, cycles| {
                let line = seg_line(d, g, cycles);
                eprintln!("### {line}");
                let _ = std::io::stderr().flush();
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&progress)
                {
                    let _ = writeln!(f, "{line}");
                }
                let _ = std::fs::write(out.join("cycles-256.tsv"), cycles_tsv(d, cycles));
            },
        )
    })
    .unwrap();
    let l = &r.looped;
    std::fs::write(out.join("cycles-256.tsv"), cycles_tsv(d, &l.cycles)).unwrap();
    std::fs::write(out.join("drives-256.tsv"), drives_tsv(&r.log, steps.0)).unwrap();
    let mut s = String::new();

    // telemetry: every segment
    for g in &l.segments {
        let end = (g.first + if g.first < M { SEGMENT } else { LEG_8.cycles }).min(TOTAL);
        let cut: Vec<Vec<PhaseCycle>> = l.cycles.iter().map(|c| c[..end].to_vec()).collect();
        say(&mut s, &seg_line(d, g, &cut));
    }
    let live: Vec<&sb::SegRun> = l.segments.iter().filter(|g| !g.cached).collect();
    let wall: f64 = live.iter().map(|g| g.meta.wall).sum();
    let live_cycles = live.len() * LEG_8.cycles;
    let peak_seg = l.segments.iter().map(|g| g.meta.peak).max().unwrap_or(0) as f64 / GIB;
    say(
        &mut s,
        &format!(
            "segments {} ({} cached, {} live), live wall {wall:.1} s ({:.2} h), mean {:.1} s/cycle, peak ngspice {peak_seg:.3} GiB, test VmHWM {:.3} GiB",
            l.segments.len(),
            l.segments.len() - live.len(),
            live.len(),
            wall / 3600.0,
            wall / live_cycles.max(1) as f64,
            vm_hwm_kib() as f64 / (1u64 << 20) as f64
        ),
    );

    // Step 2's integrity and logic terms (as gate3_run)
    let ig = integrity(d, l, (&fb, TOTAL), &ledger);
    let rot = rot_logic(l);
    let logic = ig.logic && rot && p1.logic && p2.logic;
    let want = 1 + 1 + (TOTAL / M - 1) * (M / MC);
    let mut fails: Vec<String> = ig
        .fails
        .iter()
        .filter(|x| x.as_str() != "an update is missing")
        .cloned()
        .collect();
    let dropped = ig.fails.len() - fails.len();
    if l.drives.iter().any(|x| x.len() != want) || r.log.len() + 1 != want {
        fails.push(format!(
            "an update is missing (parity mode: {want} drives per rail, log {})",
            r.log.len()
        ));
    }
    for (x, ok) in [
        (format!("res {:e} > 1e-4", ig.res), ig.res <= 1e-4),
        (format!(".ic jump {:e} V > 1e-6", ig.jump), ig.jump <= 1e-6),
        (
            format!("passive seam {:.2}x > 3", ig.seams),
            ig.seams <= 3.0,
        ),
        ("a segment's logic failed".into(), logic),
    ] {
        if !ok {
            fails.push(x);
        }
    }
    let used = l
        .segments
        .iter()
        .filter_map(|g| g.logic.as_ref().map(|x| x.used()))
        .fold(0.0, f64::max);
    say(
        &mut s,
        &format!(
            "integrity: res {:.3e}, worst .ic jump {:.3e} V, worst non-window seam16 {:.2}x, logic {logic} (table {}, 4 slices {rot}, Pass 1/2 {}/{}), peak used {used:.4}, {} other failures (whole's 1-update-per-32 term dropped: {dropped}) {:?}",
            ig.res,
            ig.jump,
            ig.seams,
            ig.logic,
            p1.logic,
            p2.logic,
            fails.len(),
            fails
        ),
    );
    for g in l.segments.iter().filter(|g| g.first > 0) {
        if let Some(x) = seam(d, &l.cycles, g.first) {
            say(
                &mut s,
                &format!(
                    "seam16 c{}{}: amp {:.2}x ({:.3e}/{:.3e}), deg {:.2}x ({:.4}°/{:.4}°)",
                    g.first,
                    if g.first.is_multiple_of(M) {
                        " (window)"
                    } else {
                        ""
                    },
                    x.amp_ratio,
                    x.amp.0,
                    x.amp.1,
                    x.deg_ratio,
                    x.deg.0,
                    x.deg.1
                ),
            );
        }
    }

    // η (Step 1's lines, logged)
    let updates: usize = l.drives.iter().map(|x| x.len() - 1).sum();
    let e = sb::energy(d, (&LOOP, &COST), &l.cycles, updates);
    say(
        &mut s,
        &format!(
            "η high loop {:.5}/{:.5} (Step 1 lines {}/{}), low loop {:.5}/{:.5}, {updates} rail updates",
            e.eta[1][0], e.eta[1][1], ETA_STEP1.0, ETA_STEP1.1, e.eta[0][0], e.eta[0][1]
        ),
    );

    // hold
    say(
        &mut s,
        &format!(
            "held {:?}: {}/8 by c255; stepper (updates held, ends) {:?}",
            l.held,
            held_by(&l.held, TOTAL - 1),
            r.holds
        ),
    );

    // 32-cycle chunk table
    let none = vec![recant_spice::bank::Cx::default(); 10];
    let rd: Vec<Vec<Reading>> = l
        .cycles
        .iter()
        .map(|c| c.iter().map(|y| pb::reading(d, &y.co.v, &none)).collect())
        .collect();
    type Quantity = (&'static str, fn(&Reading) -> f64);
    let q: [Quantity; 4] = [
        ("dV0", |x| x.dv0),
        ("H_odd", |x| x.h_odd),
        ("V_H", Reading::v_h),
        ("V_L", Reading::v_l),
    ];
    let mut t = String::from("| rail | quantity |");
    for c in (0..TOTAL).step_by(M) {
        let _ = write!(t, " c{c}..{} |", c + M - 1);
    }
    t.push_str("\n|---|---|");
    t.push_str(&"---|".repeat(TOTAL / M));
    t.push('\n');
    for (ph, x) in rd.iter().enumerate() {
        for (name, f) in q {
            let _ = write!(t, "| φ{ph} | {name} mV |");
            for c in (0..TOTAL).step_by(M) {
                let _ = write!(t, " {:+.4} |", mean(x[c..c + M].iter().map(f)) * 1e3);
            }
            t.push('\n');
        }
        let _ = write!(t, "| φ{ph} | band % |");
        for c in (0..TOTAL).step_by(M) {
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

    // lock (plain windows) and stay
    let mut plain = Vec::new();
    for w in [128..256, 192..256, 224..256] {
        let m: Vec<f64> = (0..8)
            .map(|p| mean(rd[p][w.clone()].iter().map(|x| x.dv0)))
            .collect();
        let bad: Vec<usize> = (0..8).filter(|p| m[*p].abs() > STEP2_LOCK).collect();
        say(
            &mut s,
            &format!(
                "plain lock c{}..{}: mean dV0 mV {:?}, {}/8 within 0.15{}",
                w.start,
                w.end - 1,
                m.iter()
                    .map(|v| (v * 1e7).round() / 1e4)
                    .collect::<Vec<_>>(),
                8 - bad.len(),
                if bad.is_empty() {
                    String::new()
                } else {
                    format!(", over: {bad:?}")
                }
            ),
        );
        plain.push(bad.is_empty());
    }
    for (ph, h) in l.held.iter().enumerate() {
        if let Some(h) = h.filter(|h| h + 1 < TOTAL) {
            let after: Vec<f64> = rd[ph][h + 1..].iter().map(|x| x.dv0).collect();
            let worst8 = after
                .chunks(8)
                .map(|c| mean(c.iter().copied()).abs())
                .fold(0.0, f64::max);
            say(
                &mut s,
                &format!(
                    "stay φ{ph} after c{h}: mean dV0 {:+.4} mV, worst 8-cycle |mean| {:.4} mV",
                    mean(after.iter().copied()) * 1e3,
                    worst8 * 1e3
                ),
            );
        }
    }

    // Step 2's rule, unchanged
    let v: Vec<Vec<_>> = l
        .cycles
        .iter()
        .map(|c| c.iter().map(|y| y.co.v.clone()).collect())
        .collect();
    crate::bank_slow_block_symtree_g3b::step2_windows(d, "Gate 3c Law (b)", &v, 0..8);
    let s2 = Step2 {
        dv0: l.cycles.iter().map(|c| dv0(d, c)).collect(),
        dc: dc_signs(d, l),
        logic,
        fails,
    };
    let f = step2_go(&s2);
    say(
        &mut s,
        &format!(
            "plain lock (|late dV0| <= 0.15 on c128..255 / c192..255 / c224..255): {:?}",
            plain
        ),
    );
    let verdict = if f.is_empty() {
        "GO".to_string()
    } else {
        format!("NO-GO: {}", f.join("; "))
    };
    say(
        &mut s,
        &format!("GATE 3c LAW (b) STEP 2 (256 cycles, strict): {verdict}"),
    );
    std::fs::write(out.join("summary-256.txt"), &s).unwrap();
    assert!(f.is_empty(), "{}", f.join("\n"));
}
