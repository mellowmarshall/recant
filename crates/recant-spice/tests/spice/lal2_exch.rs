//! The EXCH-RAM column of issue #730 ([`recant_spice::lal2_exch`]): its
//! deck's structure (no tools), and its real ngspice runs on the
//! calibrated ASAP7 BSIM-CMG cards (ignored: they need the tools).
//!
//! The real runs: every column height of [`x::SIZES`] at the two stage-2
//! picks (10 MHz SRAM 0.70 V, 1 MHz SRAM 0.60 V) with the median and the
//! p90 wire, TT 25 °C, with minimum (1-fin) line drivers, and three of
//! those points again with 4-fin line drivers ([`DRIVEN`]). Each point
//! is reported as it is, functional or not: a point that fails is a
//! measurement (where the bit lines' RC breaks the column). The test
//! checks each point's verdict against the measured one ([`MEASURED`])
//! and that the budget was kept. Then #736's 14 points at 10 MHz
//! ([`study::plan`]: 8 and 16 rows with 1-, 4- and 8-fin drivers, 31 rows
//! with 8), with the functional ones' energies and the cheapest one's
//! same-clock-pick `M` pinned ([`PINS`]).
//!
//! The cache is `$RECANT_EXCH_STORE/exch.tsv` when that is set (else in
//! memory); the OpenMP threads per run `$RECANT_EXCH_THREADS` (default
//! 4); the real rings per column `$RECANT_EXCH_REAL` (default 31; the
//! verdicts are checked only at the default);
//! the heights `$RECANT_EXCH_SIZES` (default all, comma-separated), the
//! points whose label contains `$RECANT_EXCH_ONLY` (default all). Run
//! with `cargo test --release -p recant-spice --test spice lal2_exch --
//! --ignored --nocapture --test-threads=1`.

#[cfg(feature = "opt-in")]
use recant_energy::WORD_BITS;
#[cfg(feature = "opt-in")]
use recant_spice::{asap7, lal2_exch_run::Setup, ngspice, s2lal_cache::Cache};
use recant_spice::{
    asap7::Flavor,
    clocks::Timing,
    lal2_chain::{Kind, Op, Wave},
    lal2_chain_jobs::wiring,
    lal2_deck_record::cells,
    lal2_exch::{self as x, Column},
    lal2_exch_10mhz as study, lal2_exch_report as rep, lal2_exch_run as xr,
    lal2_prefix::PICKS,
    lal2_ring as ring,
    lal2_wire::{Mapping, Quantile, cell_width_um},
    wire::Rc,
};

fn t10() -> Timing {
    Timing::new(PICKS[0].vdd, PICKS[0].ramp)
}

#[test]
fn exch_schedule_flips_holds_and_reads_back() {
    // the four EXCHes: 0→1, 1→0, 0→0, 1→1, each read in its read wave
    let cases: Vec<(bool, bool)> = x::EXCHS
        .iter()
        .map(|&(r, k, new)| (x::held(k, r as isize), new))
        .collect();
    assert_eq!(
        cases,
        [(false, true), (true, false), (false, false), (true, true)]
    );
    for &(r, k, new) in &x::EXCHS {
        assert_eq!(x::read_in(r as isize), Some(k));
        assert_eq!(x::write_in(r as isize + 1), Some((k, new)));
        assert_eq!(x::held(k, r as isize + 1), new);
    }
    // every MXOR reads the value its row's EXCH wrote
    for &(r, k) in &x::MXORS {
        let e = x::EXCHS.iter().find(|e| e.1 == k).unwrap();
        assert!(r > e.0 + 1 && x::held(k, r as isize) == e.2);
    }
    let s = x::spans();
    assert_eq!(s.hold, [1, 2, 7, 12, 15, 18, 19]);
    assert_eq!(s.exch, [[3, 4], [5, 6], [8, 9], [10, 11]]);
    // victims alternate 0 and 1 and never change
    assert!((0..x::CYCLES as isize).all(|c| !x::held(4, c) && x::held(5, c)));
}

#[test]
fn exch_column_has_every_row_and_no_per_row_driver() {
    let t = t10();
    for (rows, real) in [(8, 8), (16, 16), (31, 31), (64, 8), (155, 6)] {
        let col = Column::new(rows, real).unwrap();
        let c = x::chain(&col, &t);
        x::view(&c).check().unwrap();
        // the read line: one select arm per row, and the rest hold
        let Kind::Stage { op, fwd, .. } = &c.get(x::READ_LINE).unwrap().kind else {
            panic!()
        };
        assert_eq!((*op, fwd.len()), (Op::Select(rows), 2 * rows + 1));
        // every row's ports sit on the shared write lines, at the ring's
        // levels; no per-row driver exists
        for k in 0..rows {
            let [i, o] = x::ports(k);
            for (p, line, lv) in [(&i, x::WRITE_LINES[0], -1), (&o, x::WRITE_LINES[1], 8)] {
                let s = c.get(p).unwrap();
                let Kind::Link { driver, ctl, .. } = &s.kind else {
                    panic!()
                };
                assert_eq!((driver.as_str(), s.level), (line, lv));
                assert_eq!(*ctl == x::OFF, k >= x::ACTIVE, "row {k}");
            }
        }
        // the ideal sources are column-level only: none belongs to a row
        let driven: Vec<&str> = c
            .signals
            .iter()
            .filter(|s| s.kind == Kind::Driven)
            .map(|s| s.name.as_str())
            .collect();
        assert!(
            driven
                .iter()
                .all(|n| !n.starts_with('r') || n.starts_with("rest")),
            "{driven:?}"
        );
        assert_eq!(
            driven.len(),
            2 * x::ACTIVE + 4 + 12 + if real < rows { 6 } else { 0 }
        );
        // the write lines are real stages driven at the column's end
        for l in x::WRITE_LINES {
            assert!(matches!(
                c.get(l).unwrap().kind,
                Kind::Stage {
                    op: Op::Select(1),
                    ..
                }
            ));
        }
        let stages = c.signals.iter().filter(|s| {
            matches!(s.kind, Kind::Stage { .. })
                && s.name.starts_with('r')
                && s.name.as_bytes()[1].is_ascii_digit()
        });
        assert_eq!(stages.count(), real * ring::STAGES);
        // the never-selected rows: rows - ACTIVE victims (4 at 8 rows, 12
        // at 16), every one a real ring when all rows are
        let victims = (x::ACTIVE..rows).filter(|&k| x::write_select(k)[0] == x::OFF);
        assert_eq!(victims.count(), rows - x::ACTIVE);
        // only the accessed rows' write selects ever rise
        for (name, w) in &c.extras {
            let Wave::Windows { windows, invert } = w else {
                panic!()
            };
            let on = !windows.is_empty();
            assert_eq!(on, !name.starts_with(x::OFF), "{name}");
            if name.starts_with("wa") && !invert {
                assert_eq!(windows.len(), 1);
                let edge = t.cycle() * 3.0 + ring::SWITCH_TICKS[0] as f64 * t.tick();
                if name == "wa0" {
                    assert!((windows[0].0 - edge).abs() < 1e-15);
                }
            }
        }
    }
    assert!(Column::new(31, 3).is_err() && Column::new(31, 32).is_err());
}

#[test]
fn exch_deck_has_the_wired_bit_lines_and_all_rows() {
    let t = t10();
    let (rows, q) = (31, Quantile::Median);
    let col = Column::new(rows, rows).unwrap();
    let c = x::chain(&col, &t);
    let w = wiring(q).unwrap();
    let pair = cells(Flavor::Sram);
    let p = xr::Point {
        pick: PICKS[0],
        q,
        col,
    };
    let body = xr::body(&p, &c, &w, &pair).unwrap();
    // the bit lines: N pitches of M2 by the #17 rail rule
    let pitch = cell_width_um(x::ROW_TRANSISTORS) * Mapping::factor(q);
    let m2 = Rc::asap7().layer("M2").unwrap().clone();
    let line = x::bitline(rows, q).unwrap();
    assert!((line.r - rows as f64 * pitch * m2.r_per_um).abs() < 1e-9);
    assert!(line.c > 40e-15 && line.r > 7e3, "{line:?}");
    for wire in x::bitline_wires() {
        let rs: Vec<&str> = body
            .lines()
            .filter(|l| l.starts_with(&format!("Rw{wire}_")))
            .collect();
        assert_eq!(rs.len(), 4, "{wire}");
        let r: f64 = rs
            .iter()
            .map(|l| l.split(' ').nth(3).unwrap().parse::<f64>().unwrap())
            .sum();
        assert!((r - line.r).abs() < 1e-6 * line.r, "{wire}: {r}");
    }
    // every row's ring stages, ports and write switches are in the deck,
    // and every T-gate of a row's in-port reaches the shared line's far end
    for k in 0..rows {
        for j in 0..ring::STAGES {
            assert!(body.contains(&format!(" r{k}s{j}_1h")), "row {k} stage {j}");
        }
        let sel = x::write_select(k)[0].clone();
        let to_line = format!(" wbi_1h {sel} r{k}in_1h 0 ");
        assert!(body.contains(&to_line), "row {k}: {to_line}");
    }
    // the line drivers at 4 fins: every device of the three line-driving
    // stages (31 arms and the two drivers), none of a row's switches or
    // rings, nor the sense stage
    let p4 = xr::Point {
        col: col.driven_by(4),
        ..p
    };
    let b4 = xr::body(&p4, &c, &w, &pair).unwrap();
    let wide: Vec<&str> = b4.lines().filter(|l| l.ends_with(" nfin=4")).collect();
    // per wire, a forward and a reverse select gate (rest hold, 9 per arm,
    // the output clamp) and two enable T-gates
    let select = |arms: usize| 2 * (2 + 9 * arms) + 2 * 2;
    assert_eq!(wide.len(), 2 * select(rows) + 2 * 2 * select(1));
    assert!(
        wide.iter()
            .all(|l| !l.contains("r0in_") && !l.contains("rbl_d"))
    );
    assert_eq!(b4.lines().count(), body.lines().count());
    assert_ne!(p4.label(), p.label());
    // the ring cell's transistors: the row rule's
    assert_eq!(x::ROW_TRANSISTORS, 226);
    let n = ring::netlist(&pair, ring::STAGES).transistors() / ring::VALUES.len();
    assert_eq!(n + 18, x::ROW_TRANSISTORS);
    // the key holds the deck and the model text
    let k1 = xr::key(&p, recant_spice::vdd_flavor::Cond::TYPICAL, &body, "card a");
    let k2 = xr::key(&p, recant_spice::vdd_flavor::Cond::TYPICAL, &body, "card b");
    let k3 = xr::key(
        &p,
        recant_spice::vdd_flavor::Cond::TYPICAL,
        &format!("{body}*"),
        "card a",
    );
    assert!(k1 != k2 && k1 != k3 && k1.contains("N31 real31 SRAM"));
    // the decoder: dec5_31 measured, dec6_64 by its stages, none for 155
    assert_eq!(
        rep::stages(&rep::DEC6_64),
        24 + 64 + rep::DEC6_64.net().copy_stages()
    );
    assert!(
        rep::decoder(&p)
            .unwrap()
            .is_some_and(|d| d.own > 0.0 && d.dlv > 0.0)
    );
    let big = xr::Point {
        col: Column::new(155, 6).unwrap(),
        ..p
    };
    assert!(rep::decoder(&big).unwrap().is_none());
}

#[test]
fn exch_sub_column_decks_are_all_real_with_wired_lines() {
    // #736: 8 and 16 rows, all real rings, the bit lines N pitches of M2
    // for both wires, drivers at 1, 4 and 8 fins, decoders 3→8 and 4→16
    let t = t10();
    let pair = cells(Flavor::Sram);
    let m2 = Rc::asap7().layer("M2").unwrap().clone();
    for q in Quantile::ALL {
        let w = wiring(q).unwrap();
        let pitch = cell_width_um(x::ROW_TRANSISTORS) * Mapping::factor(q);
        let (l8, l16) = (x::bitline(8, q).unwrap(), x::bitline(16, q).unwrap());
        assert!((l16.r - 2.0 * l8.r).abs() < 1e-9 * l16.r);
        assert!((l16.c - 2.0 * l8.c).abs() < 1e-9 * l16.c);
        for rows in [8, 16] {
            let col = Column::new(rows, rows).unwrap();
            let c = x::chain(&col, &t);
            x::view(&c).check().unwrap();
            let line = x::bitline(rows, q).unwrap();
            assert!((line.r - rows as f64 * pitch * m2.r_per_um).abs() < 1e-9);
            let p = xr::Point {
                pick: PICKS[0],
                q,
                col,
            };
            let body = xr::body(&p, &c, &w, &pair).unwrap();
            // no ideal ring node: every row is a real ring
            assert!(!body.contains("u0s0_") && !body.contains("u1s0_"));
            for k in 0..rows {
                for j in 0..ring::STAGES {
                    assert!(body.contains(&format!(" r{k}s{j}_1h")), "{rows}: {k} {j}");
                }
            }
            for wire in x::bitline_wires() {
                let r: f64 = body
                    .lines()
                    .filter(|l| l.starts_with(&format!("Rw{wire}_")))
                    .map(|l| l.split(' ').nth(3).unwrap().parse::<f64>().unwrap())
                    .sum();
                assert!((r - line.r).abs() < 1e-6 * line.r, "{rows} {wire}: {r}");
            }
            let select = |arms: usize| 2 * (2 + 9 * arms) + 2 * 2;
            for fins in [4, 8] {
                let pf = xr::Point {
                    col: col.driven_by(fins),
                    ..p
                };
                let b = xr::body(&pf, &c, &w, &pair).unwrap();
                let tag = format!(" nfin={fins}");
                let wide = b.lines().filter(|l| l.ends_with(&tag)).count();
                assert_eq!(wide, 2 * select(rows) + 2 * 2 * select(1));
                assert_eq!(pf.label(), format!("N{rows}/10MHz/{}/x{fins}", q.name()));
            }
            // the decoder: dec3_8 / dec4_16 priced per stage from dec5_31
            let d = rep::decoder(&p).unwrap().unwrap();
            let d31 = rep::decoder(&xr::Point {
                col: Column::new(31, 31).unwrap(),
                ..p
            })
            .unwrap()
            .unwrap();
            let spec = if rows == 8 { rep::DEC3_8 } else { rep::DEC4_16 };
            let k =
                rep::stages(&spec) as f64 / rep::stages(&recant_spice::lal2_decoder::INDEX) as f64;
            assert!((d.own - k * d31.own).abs() < 1e-9 * d31.own && k < 1.0);
        }
    }
    // the study's plan: 14 points, all at 10 MHz, every row real
    let plan = study::plan().unwrap();
    assert_eq!(plan.len(), 14);
    assert!(
        plan.iter()
            .all(|p| p.pick.hz == 10e6 && p.col.real == p.col.rows)
    );
}

#[cfg(feature = "opt-in")]
fn env_or<T: std::str::FromStr>(k: &str, d: T) -> T {
    std::env::var(k)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn exch_column_real_runs() {
    let store = std::env::var_os("RECANT_EXCH_STORE").map(std::path::PathBuf::from);
    let mut cache = Cache::open(store.map(|s| s.join("exch.tsv"))).unwrap();
    let real_cap: usize = env_or("RECANT_EXCH_REAL", REAL_CAP);
    let sizes: Vec<usize> = std::env::var("RECANT_EXCH_SIZES")
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_else(|_| x::SIZES.to_vec());
    let tools = asap7::tools_dir();
    let log = |m: &str| eprintln!("{m}");
    let setup = Setup {
        tools: &tools,
        threads: env_or("RECANT_EXCH_THREADS", 4),
        bytes: env_or::<u64>("RECANT_EXCH_MIB", 3000) << 20,
        log: &log,
    };
    let mut plan = xr::plan(&sizes, &|rows| rows.min(real_cap)).unwrap();
    let wide: Vec<xr::Point> = plan
        .iter()
        .filter(|p| DRIVEN.contains(&p.label().as_str()))
        .map(|p| xr::Point {
            col: p.col.driven_by(4),
            ..*p
        })
        .collect();
    plan.extend(wide);
    plan.extend(study::plan().unwrap());
    let mut runs = Vec::new();
    let only = std::env::var("RECANT_EXCH_ONLY").unwrap_or_default();
    let wanted = |p: &xr::Point| p.label().contains(only.as_str());
    for p in plan.into_iter().filter(wanted) {
        let r = xr::run(&setup, &mut cache, &p).unwrap();
        let f = r.map(|(c, run)| xr::figures(&p, &c, &run));
        runs.push((p, f));
    }
    eprintln!("\n{}", rep::markdown(&runs));
    eprintln!("{}", rep::details(&runs).unwrap());
    // every point's verdict is the one measured (module notes of
    // lal2_exch): a deck change is a new key, so this pins the physics
    for (p, f) in &runs {
        let want = MEASURED.iter().find(|m| m.0 == p.label()).map(|m| m.1);
        let got = f.as_ref().map(|f| f.functional).ok();
        if let (Some(w), true) = (want, real_cap == REAL_CAP) {
            assert_eq!(got, Some(w), "{}: {f:?}", p.label());
        }
        if p.label() == "N31/1MHz/median/x4" && real_cap == REAL_CAP {
            let f = f.as_ref().expect("functional point figures");
            let ex = f.exch_mean();
            let mx = f.mxor_mean();
            assert!(
                (ex.own - 3.764e-15).abs() < 0.05e-15 && (ex.dlv - 38.81e-15).abs() < 0.5e-15,
                "functional EXCH energy shifted: {ex:?}"
            );
            assert!(
                (mx.own - 2.370e-15).abs() < 0.05e-15 && (mx.dlv - 19.05e-15).abs() < 0.3e-15,
                "functional MXOR energy shifted: {mx:?}"
            );
            assert!(
                (f.ring.own - 0.1135e-15).abs() < 0.005e-15
                    && (f.ring.dlv - 3.764e-15).abs() < 0.05e-15,
                "functional ring hold shifted: {:?}",
                f.ring
            );
            let (e, [lo, mid, hi]) = rep::word(p, f).unwrap();
            let mid_hi = rep::price(e, rep::ETAS[1], rep::R_CT[1]);
            assert!(
                (lo - 0.183e-12).abs() < 0.005e-12
                    && (mid - 0.206e-12).abs() < 0.005e-12
                    && (mid_hi - 0.212e-12).abs() < 0.005e-12
                    && (hi - 0.248e-12).abs() < 0.005e-12,
                "functional word price shifted: {lo:e} {mid:e} {mid_hi:e} {hi:e}"
            );
        }
        if let (Some(pin), Ok(f)) = (PINS.iter().find(|x| x.0 == p.label()), f) {
            pin_10mhz(p, f, pin);
        }
    }
    let ran: Vec<String> = runs.iter().map(|r| r.0.label()).collect();
    let pinned = PINS.iter().map(|x| x.0).chain(["N31/1MHz/median/x4"]);
    for l in pinned.filter(|l| !ran.iter().any(|r| r == l)) {
        eprintln!("energy pins of {l} not checked: the point was not run");
    }
    if real_cap != REAL_CAP {
        eprintln!(
            "MEASURED verdicts and N31/1MHz/median/x4 energy pins not checked: RECANT_EXCH_REAL={real_cap} != {REAL_CAP}"
        );
    }
    let (_, bad) = ngspice::audit();
    assert!(bad.is_empty(), "{bad:?}");
}

/// The functional 10 MHz points' energies (#736), aJ per bit: EXCH,
/// ring hold and held bit with column share (own, delivered each), and
/// the word EXCH price at `ETAS[1]` (`0.9836` since #743; `0.9837` in
/// #736; low r, high r), pJ.
#[cfg(feature = "opt-in")]
type Pin = (&'static str, [f64; 6], [f64; 2]);

#[cfg(feature = "opt-in")]
const PINS: [Pin; 7] = [
    (
        "N8/10MHz/median/x4",
        [1046.3, 15533.3, 72.0, 5258.2, 86.2, 5815.8],
        [0.066, 0.068],
    ),
    (
        "N8/10MHz/p90/x4",
        [1365.4, 17245.1, 148.7, 7263.9, 163.3, 7879.8],
        [0.081, 0.084],
    ),
    (
        "N8/10MHz/median/x8",
        [1002.2, 21031.1, 77.6, 5473.3, 102.5, 6231.6],
        [0.074, 0.078],
    ),
    (
        "N8/10MHz/p90/x8",
        [1120.7, 22614.2, 160.8, 7482.2, 186.0, 8299.0],
        [0.083, 0.086],
    ),
    (
        "N16/10MHz/median/x4",
        [3948.3, 29201.0, 60.2, 5252.1, 70.5, 5692.2],
        [0.187, 0.192],
    ),
    (
        "N16/10MHz/median/x8",
        [3237.9, 37331.5, 68.3, 5468.1, 88.6, 6051.0],
        [0.179, 0.185],
    ),
    (
        "N16/10MHz/p90/x8",
        [4077.0, 40795.3, 143.5, 7474.6, 163.9, 8106.5],
        [0.216, 0.223],
    ),
];

/// Check point `p`'s figures `f` against its pin, and for the cheapest
/// functional point (N8, median, 4 fins) its same-clock-pick `M`.
#[cfg(feature = "opt-in")]
fn pin_10mhz(p: &xr::Point, f: &xr::Figures, pin: &Pin) {
    use recant_spice::lal2_exch_m::{CRC32, SHA256};
    assert!(f.functional, "{}: no longer functional", pin.0);
    let hb = f.hold_bit(p.col.rows);
    let got = [f.exch_mean(), f.ring, hb].map(|e| [e.own, e.dlv]);
    for (g, w) in got.iter().flatten().zip(pin.1) {
        assert!(
            (g * 1e18 - w).abs() < 0.002 * w + 0.1,
            "{}: {g:e} vs {w} aJ",
            pin.0
        );
    }
    let (e, _) = rep::word(p, f).unwrap();
    let word = [0, 1].map(|i| rep::price(e, rep::ETAS[1], rep::R_CT[i]));
    for (g, w) in word.iter().zip(pin.2) {
        assert!(
            (g * 1e12 - w).abs() < 0.0006,
            "{}: word {g:e} vs {w} pJ",
            pin.0
        );
    }
    if pin.0 != "N8/10MHz/median/x4" {
        return;
    }
    let hold = [0, 1].map(|i| rep::price(hb, rep::ETAS[1], rep::R_CT[i]));
    let near =
        |m: [f64; 2], w: [f64; 2]| (m[0] - w[0]).abs() < 0.006 && (m[1] - w[1]).abs() < 0.006;
    let bank = |words: f64| hold.map(|h| h * words * WORD_BITS as f64);
    for (wl, access, banks) in [
        (
            SHA256,
            [8.82, 39.47],
            [[6.59, 16.28], [3.74, 5.89], [0.97, 1.12]],
        ),
        (
            CRC32,
            [0.87, 1.28],
            [[0.76, 1.08], [0.57, 0.74], [0.21, 0.24]],
        ),
    ] {
        let m = wl.m(Some(word), [0.0; 2]).unwrap();
        assert!(near(m, access), "{} access-only M {m:?}", wl.name);
        for (words, want) in [16.0, 64.0, 384.0].into_iter().zip(banks) {
            let m = wl.m(Some(word), bank(words)).unwrap();
            assert!(near(m, want), "{} {words}-word M {m:?}", wl.name);
        }
    }
}

/// The real rings per column run: all 31 of the shortest; 31 of the
/// taller ones, whose other rows keep every device on the lines.
#[cfg(feature = "opt-in")]
const REAL_CAP: usize = 31;

/// The points also run with 4-fin line drivers.
#[cfg(feature = "opt-in")]
const DRIVEN: [&str; 3] = ["N31/1MHz/median", "N31/10MHz/median", "N64/1MHz/median"];

/// The measured verdicts (functional or not), MSIGaming 2026-11-23
/// (#730 and #736).
#[cfg(feature = "opt-in")]
const MEASURED: [(&str, bool); 29] = [
    ("N31/10MHz/median", false),
    ("N31/10MHz/p90", false),
    ("N31/1MHz/median", false),
    ("N31/1MHz/p90", false),
    ("N64/10MHz/median", false),
    ("N64/10MHz/p90", false),
    ("N64/1MHz/median", false),
    ("N64/1MHz/p90", false),
    ("N155/10MHz/median", false),
    ("N155/10MHz/p90", false),
    ("N155/1MHz/median", false),
    ("N155/1MHz/p90", false),
    ("N31/1MHz/median/x4", true),
    ("N31/10MHz/median/x4", false),
    ("N64/1MHz/median/x4", false),
    // #736: the 10 MHz sub-columns, every row a real ring
    ("N8/10MHz/median", false),
    ("N8/10MHz/p90", false),
    ("N8/10MHz/median/x4", true),
    ("N8/10MHz/p90/x4", true),
    ("N8/10MHz/median/x8", true),
    ("N8/10MHz/p90/x8", true),
    ("N16/10MHz/median", false),
    ("N16/10MHz/p90", false),
    ("N16/10MHz/median/x4", true),
    ("N16/10MHz/p90/x4", false),
    ("N16/10MHz/median/x8", true),
    ("N16/10MHz/p90/x8", true),
    ("N31/10MHz/median/x8", false),
    ("N31/10MHz/p90/x8", false),
];
