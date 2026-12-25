//! The hierarchical EXCH-RAM bank slice of issue #740
//! ([`recant_spice::lal2_exch_hier`]): its deck's structure (no tools).

#[cfg(feature = "opt-in")]
use recant_energy::WORD_BITS;
use recant_spice::asap7::Flavor;
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain::{Kind, Op};
use recant_spice::lal2_deck_record::cells;
use recant_spice::lal2_exch::{self as x};
use recant_spice::lal2_exch_hier::{self as h, Bank};
use recant_spice::lal2_exch_hier_run as hr;
use recant_spice::lal2_exch_report as rep;
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_ring as ring;
use recant_spice::lal2_wire::Quantile;

fn t10() -> Timing {
    Timing::new(PICKS[0].vdd, PICKS[0].ramp)
}

#[test]
fn bank_chain_is_hierarchical_and_checks() {
    let t = t10();
    for subs in h::SUBS {
        let bank = Bank::new(subs, 8, 2, 4, 4).unwrap();
        let c = h::chain(&bank, &t);
        h::view(&c).check().unwrap();
        // the global read: one arm per sub-column, reading each local line
        let Kind::Stage { op, fwd, rev, .. } = &c.get(h::GLOBAL_READ).unwrap().kind else {
            panic!()
        };
        assert_eq!((*op, fwd.len()), (Op::Select(subs), 2 * subs + 1));
        for s in 0..subs {
            let [rbl, rbr, wbi, wbo] = h::local_lines(s);
            assert_eq!(fwd[2 * s + 1], rbl);
            assert_eq!(rev[2 * s + 1], rbr);
            // every sub-column's local write stages read the global lines
            for (line, g) in [(&wbi, 0), (&wbo, 2)] {
                let Kind::Stage { op, fwd, rev, .. } = &c.get(line).unwrap().kind else {
                    panic!()
                };
                assert_eq!(*op, Op::Select(1));
                assert_eq!(fwd[1], h::GLOBAL_WRITE[g]);
                assert_eq!(rev[1], h::GLOBAL_WRITE[g + 1]);
            }
            // the local read and its copy: one arm per row
            for l in [&rbl, &rbr] {
                let Kind::Stage { op, .. } = &c.get(l).unwrap().kind else {
                    panic!()
                };
                assert_eq!(*op, Op::Select(8));
            }
        }
        // every row's ports sit on its own sub-column's local lines
        for k in 0..bank.words() {
            let [i, o] = x::ports(k);
            let [_, _, wbi, wbo] = h::local_lines(bank.sub(k));
            for (p, line) in [(&i, &wbi), (&o, &wbo)] {
                let Kind::Link { driver, ctl, .. } = &c.get(p).unwrap().kind else {
                    panic!()
                };
                assert_eq!(driver, line);
                assert_eq!(*ctl == x::OFF, k >= x::ACTIVE, "row {k}");
            }
        }
        // sub-columns 0 and 1 are real rings, the rest ideal
        let stages = c.signals.iter().filter(|s| {
            matches!(s.kind, Kind::Stage { .. })
                && s.name.starts_with('r')
                && s.name.as_bytes()[1].is_ascii_digit()
        });
        assert_eq!(stages.count(), 16 * ring::STAGES);
        // only sub-column 0's lines carry values
        for s in 1..subs {
            for l in h::local_lines(s) {
                assert!(c.get(&l).unwrap().values.iter().all(Option::is_none));
            }
        }
        assert_eq!(c.loads[0].from, h::GLOBAL_READ);
        assert_eq!(c.loads[0].ph, 3);
    }
    assert!(Bank::new(1, 8, 1, 1, 1).is_err() && Bank::new(4, 4, 1, 1, 1).is_err());
    assert!(Bank::new(4, 8, 5, 1, 1).is_err());
}

#[test]
fn bank_deck_has_local_and_global_wires_and_sized_drivers() {
    let t = t10();
    let pair = cells(Flavor::Sram);
    let q = Quantile::Median;
    let bank = Bank::new(4, 8, 2, 4, 8).unwrap();
    let p = hr::Point { bank, q };
    let c = h::chain(&bank, &t);
    let body = hr::body(&p, &c, &pair).unwrap();
    let r_of = |w: &str| -> f64 {
        body.lines()
            .filter(|l| l.starts_with(&format!("Rw{w}_")))
            .map(|l| l.split(' ').nth(3).unwrap().parse::<f64>().unwrap())
            .sum()
    };
    let (loc, glo) = (x::bitline(8, q).unwrap(), x::bitline(32, q).unwrap());
    for (u, rows, _, _) in h::lines(&bank) {
        let want = if rows == 32 { glo.r } else { loc.r };
        for l in 0..2u8 {
            let w = recant_spice::lal2_chain::wire(&u, l);
            assert!((r_of(&w) - want).abs() < 1e-6 * want, "{w}");
        }
    }
    // global devices at 8 fins, local at 4, none of a ring or a switch
    let n8 = body.lines().filter(|l| l.ends_with(" nfin=8")).count();
    let n4 = body.lines().filter(|l| l.ends_with(" nfin=4")).count();
    let select = |arms: usize| 2 * (2 + 9 * arms) + 2 * 2;
    assert_eq!(n8, 2 * select(4) + 4 * 2 * select(1));
    assert_eq!(n4, 4 * (2 * 2 * select(8) + 2 * 2 * select(1)));
    assert!(
        !body
            .lines()
            .any(|l| l.starts_with('N') && l.contains("r0s0_f") && !l.ends_with("nfin=1"))
    );
    // the key carries the bank
    let k = hr::key(&p, recant_spice::vdd_flavor::Cond::TYPICAL, &body, "m");
    assert!(k.starts_with("exch-hier S4 N8 real2 l4 g8 SRAM"), "{k}");
    assert_eq!(p.label(), "S4xN8/median/l4g8");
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
fn exch_bank_real_runs() {
    use recant_spice::lal2_exch_run::Setup;
    use recant_spice::s2lal_cache::Cache;
    let store = std::env::var_os("RECANT_HIER_STORE").map(std::path::PathBuf::from);
    let mut cache = Cache::open(store.map(|s| s.join("hier.tsv"))).unwrap();
    let tools = recant_spice::asap7::tools_dir();
    let log = |m: &str| eprintln!("{m}");
    let setup = Setup {
        tools: &tools,
        threads: env_or("RECANT_HIER_THREADS", 4),
        bytes: env_or::<u64>("RECANT_HIER_MIB", 6000) << 20,
        log: &log,
    };
    let only = std::env::var("RECANT_HIER_ONLY").unwrap_or_default();
    let mut runs = Vec::new();
    for p in hr::plan().unwrap() {
        if !only.is_empty() && !only.split(',').any(|o| p.label() == o) {
            continue;
        }
        let r = hr::run(&setup, &mut cache, &p).unwrap();
        let f = r.map(|(c, run)| hr::figures(&p, &c, &run));
        runs.push((p, f));
    }
    eprintln!("\n{}", recant_spice::lal2_exch_hier_report::markdown(&runs));
    let singles = singles(&setup);
    eprintln!(
        "{}",
        recant_spice::lal2_exch_hier_report::details(&runs, &singles).unwrap()
    );
    if only.is_empty() {
        pin(&runs, &singles);
    }
    let (made, bad) = recant_spice::ngspice::audit();
    assert!(bad.is_empty(), "{bad:?}");
    if std::env::var_os("RECANT_HIER_REPLAY").is_some() {
        assert_eq!(made, 0, "a replay ran ngspice");
    }
}

/// #736's N8 4-fin single sub-column per wire with #740's accounting,
/// read from `$RECANT_EXCH_736` (its `exch.tsv`; never run here).
#[cfg(feature = "opt-in")]
fn singles(setup: &recant_spice::lal2_exch_run::Setup) -> Vec<(Quantile, [f64; 2])> {
    use recant_spice::lal2_exch_run as xr;
    let Some(path) = std::env::var_os("RECANT_EXCH_736") else {
        eprintln!("#736's single sub-column with #740's accounting not read: no RECANT_EXCH_736");
        return Vec::new();
    };
    let mut cache = recant_spice::s2lal_cache::Cache::open(Some(path.into())).unwrap();
    let mut v = Vec::new();
    for q in Quantile::ALL {
        let col = x::Column::new(8, 8).unwrap().driven_by(4);
        let p = xr::Point {
            pick: PICKS[0],
            q,
            col,
        };
        let (chain, run) = xr::run(setup, &mut cache, &p).unwrap().unwrap();
        let w = recant_spice::lal2_exch_hier_report::single(&p, &chain, &run).unwrap();
        v.push((q, w));
    }
    v
}

#[test]
fn sub_column_rail_fins_scale_from_301s_domain() {
    use recant_spice::lal2_exch_hier_m::rail_fins;
    let t = t10();
    let pair = cells(Flavor::Sram);
    let d = rail_fins(
        &recant_spice::lal2_restart::Plan::CHOSEN.chain(&t),
        None,
        &|_| true,
    );
    assert_eq!(d, 160);
    let bank = Bank::new(4, 8, 2, 4, 4).unwrap();
    let p = hr::Point {
        bank,
        q: Quantile::Median,
    };
    let c = h::chain(&bank, &t);
    let body = hr::body(&p, &c, &pair).unwrap();
    // one ring: 8 stages of (16 clock + 4 helper) 1-fin terminals
    let ring0 = rail_fins(&c, Some(&body), &|u| u.starts_with("r8s"));
    assert_eq!(ring0, 8 * 20);
    let lines = h::local_lines(1);
    let mine = |u: &str| {
        lines.iter().any(|l| l == u)
            || (u.starts_with('r')
                && u[1..]
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
                    .and_then(|k| k.parse::<usize>().ok())
                    .is_some_and(|k| (8..16).contains(&k)))
    };
    // 8 * 160 ring terminals + 336 local-line terminals (4-fin in the edited deck)
    assert_eq!(rail_fins(&c, None, &mine), 1616);
    assert_eq!(rail_fins(&c, Some(&body), &mine), 8 * 160 + 336 * 4);
}

/// The measured verdicts and worst `used` (MSIGaming, 2026-11-23, #740).
#[cfg(feature = "opt-in")]
const MEASURED: [(&str, bool, f64); 13] = [
    ("S4xN8/median/l4g4", false, 1.47),
    ("S8xN8/median/l4g4", false, 2.77),
    ("S16xN8/median/l4g4", false, 9.29),
    ("S4xN8/median/l4g8/M6", true, 0.92),
    ("S4xN8/p90/l4g8/M6", false, 1.05),
    ("S8xN8/median/l4g8/M6", false, 1.70),
    ("S8xN8/median/l4g16/M6", false, 1.23),
    ("S4xN8/median/l4g8/M8", true, 0.52),
    ("S4xN8/p90/l4g8/M8", true, 0.61),
    ("S8xN8/median/l4g8/M8", false, 1.09),
    ("S8xN8/median/l4g16/M8", true, 0.71),
    ("S8xN8/p90/l4g16/M8", true, 0.84),
    ("S16xN8/median/l4g16/M8", false, 1.59),
];

/// The functional points: mean EXCH and held bit with bank share (own,
/// delivered, aJ), and the word EXCH at `ETAS[1]` (`0.9836` since #743;
/// `0.9837` in #740; low r, high r, pJ).
const ENERGY: [(&str, [f64; 4], [f64; 2]); 5] = [
    (
        "S4xN8/median/l4g8/M6",
        [13561.5, 108181.4, 104.3, 6596.8],
        [0.639, 0.655],
    ),
    (
        "S4xN8/median/l4g8/M8",
        [5552.6, 75151.6, 104.3, 6596.8],
        [0.323, 0.335],
    ),
    (
        "S4xN8/p90/l4g8/M8",
        [6748.8, 83964.4, 192.4, 8720.9],
        [0.381, 0.394],
    ),
    (
        "S8xN8/median/l4g16/M8",
        [12582.9, 133551.7, 99.3, 6587.5],
        [0.654, 0.674],
    ),
    (
        "S8xN8/p90/l4g16/M8",
        [16979.9, 149889.0, 178.6, 8704.2],
        [0.828, 0.851],
    ),
];

/// The `M` of the two M8 median points: `sha256::compress` access only,
/// 384-word bank unstopped, stopped with 16 and 64 live words;
/// `crc32::checksum` access only (#736's and post-#741 counts); the
/// sub-column break-even (cycles).
#[cfg(feature = "opt-in")]
type MPin = (&'static str, [[f64; 2]; 6], [f64; 2]);

#[cfg(feature = "opt-in")]
const M_PINS: [MPin; 2] = [
    (
        "S4xN8/median/l4g8/M8",
        [
            [8.07, 28.20],
            [0.90, 1.04],
            [4.89, 8.93],
            [3.10, 4.49],
            [0.81, 1.16],
            [0.82, 1.19],
        ],
        [64.0, 68.0],
    ),
    (
        "S8xN8/median/l4g16/M8",
        [
            [7.23, 20.21],
            [0.90, 1.04],
            [4.54, 7.85],
            [2.97, 4.23],
            [0.74, 1.03],
            [0.77, 1.08],
        ],
        [64.0, 69.0],
    ),
];

/// Check every point against its measured verdict, energies and `M`, and
/// #736's single sub-column with this accounting.
#[cfg(feature = "opt-in")]
fn pin(runs: &[(hr::Point, Result<hr::Figures, String>)], singles: &[(Quantile, [f64; 2])]) {
    use recant_spice::lal2_exch_hier_m::{self as hm, CRC32_741, SHA256, SubColumn};
    use recant_spice::lal2_exch_hier_report as hrep;
    assert_eq!(runs.len(), MEASURED.len());
    for ((p, f), (label, ok, used)) in runs.iter().zip(MEASURED) {
        assert_eq!(p.label(), label);
        let f = f.as_ref().expect("every point finished");
        let u = f.margins.iter().map(|m| m.used).fold(0.0, f64::max);
        assert_eq!(f.functional, ok, "{label}");
        assert!((u - used).abs() < 0.006, "{label}: used {u}");
        // no disturb: the victims and the unselected local lines stay put
        assert!(
            f.margins[1].track < 0.015 && f.margins[2].track < 0.015,
            "{label}"
        );
        assert!(f.margins[5].track < 0.002, "{label}");
        let Some((_, e, w)) = ENERGY.iter().find(|y| y.0 == label) else {
            assert!(!ok, "{label}: functional without pins");
            continue;
        };
        let hb = f.hold_bit(&p.bank);
        let got = [f.exch.own, f.exch.dlv, hb.own, hb.dlv];
        for (g, want) in got.iter().zip(e) {
            assert!(
                (g * 1e18 - want).abs() < 0.002 * want.abs() + 0.1,
                "{label}: {g:e} vs {want} aJ"
            );
        }
        let (_, price) = hrep::word(p, f).unwrap();
        for (g, want) in [price[1], price[2]].iter().zip(w) {
            assert!(
                (g * 1e12 - want).abs() < 0.0006,
                "{label}: word {g:e} vs {want} pJ"
            );
        }
        let Some((_, m, be)) = M_PINS.iter().find(|y| y.0 == label) else {
            continue;
        };
        let word = [price[1], price[2]];
        let hold = [0, 1].map(|i| {
            recant_spice::lal2_exch_report::price(hb, rep::ETAS[1], rep::R_CT[i]) * WORD_BITS as f64
        });
        let sub = SubColumn::of(p, f).unwrap();
        let bank = |words: f64| hold.map(|h| h * words);
        let got = [
            SHA256.m(Some(word), [0.0; 2]).unwrap(),
            SHA256.m(Some(word), bank(hm::BANK as f64)).unwrap(),
            SHA256.m(Some(word), sub.stopped_bank(&SHA256, 16)).unwrap(),
            SHA256.m(Some(word), sub.stopped_bank(&SHA256, 64)).unwrap(),
            recant_spice::lal2_exch_m::CRC32
                .m(Some(word), [0.0; 2])
                .unwrap(),
            CRC32_741.m(Some(word), [0.0; 2]).unwrap(),
        ];
        for (g, want) in got.iter().zip(m) {
            let near = (g[0] - want[0]).abs() < 0.006 && (g[1] - want[1]).abs() < 0.006;
            assert!(near, "{label}: M {g:?} vs {want:?}");
        }
        let b = sub.breakeven();
        assert!(
            (b[1] - be[0]).abs() < 0.6 && (b[0] - be[1]).abs() < 0.6,
            "{label}: {b:?}"
        );
    }
    let want = [
        (Quantile::Median, [0.065, 0.068]),
        (Quantile::P90, [0.079, 0.082]),
    ];
    if !singles.is_empty() {
        for ((q, g), (wq, w)) in singles.iter().zip(want) {
            assert_eq!(*q, wq);
            for (a, b) in g.iter().zip(w) {
                assert!((a * 1e12 - b).abs() < 0.0006, "{q:?}: {a:e} vs {b} pJ");
            }
        }
    }
}

/// `recant_energy::EXCH_HIER_TSV` (#996) is the record of [`ENERGY`]: one
/// row per functional point, per bit in joules, and its decoder columns
/// exactly the report's decoders over the access's cycles.
#[test]
fn exch_hier_tsv_is_the_measured_record() {
    use recant_energy::measured::Table;
    use recant_spice::lal2_exch_hier_report as hrep;
    let t = Table::parse(recant_energy::EXCH_HIER_TSV, "point").unwrap();
    let plan = hr::plan().unwrap();
    assert_eq!(t.rows.len(), ENERGY.len());
    for (label, e, _) in ENERGY {
        let row = t.one(&[("point", label)]).unwrap();
        let p = plan.iter().find(|p| p.label() == label).unwrap();
        let (pk, cell) = (p.pick(), |c: &str| row.cell(c).unwrap().to_string());
        assert_eq!(cell("clock_hz"), format!("{}", pk.hz));
        assert_eq!(cell("flavor"), pk.flavor.lib());
        assert_eq!(cell("vdd_v"), format!("{:.2}", pk.vdd));
        assert_eq!([cell("wire"), cell("corner")], [p.q.name(), "TT"]);
        assert_eq!(cell("temp_c"), "25");
        assert_eq!(row.num("words").unwrap(), p.bank.words() as f64);
        let cols = ["exch_own_j", "exch_dlv_j", "hold_own_j", "hold_dlv_j"];
        for (c, want) in cols.iter().zip(e) {
            let got = row.num(c).unwrap();
            assert!((got - want * 1e-18).abs() < 1e-9 * got, "{label} {c}");
        }
        let [l, u] = hrep::decoders(p)
            .unwrap()
            .map(|d| d.times(rep::DECODE_CYCLES));
        let d = l + u;
        assert_eq!(row.num("decoders_own_j").unwrap(), d.own, "{label}");
        assert_eq!(row.num("decoders_dlv_j").unwrap(), d.dlv, "{label}");
    }
}
