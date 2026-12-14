//! App 4, `system_battery_analyzer` (`recant_cli::apps_battery`, #54): the
//! CR2032 / harvester / ADC-IO / Tier-2 NVM system ledger on the live runs
//! of App 1 (`apps_grid`), App 2's native `ekf_1d_q16.rc` stream
//! (`apps_battery_ekf`) and App 3 (`apps_vib`, `apps_vib_onnx` on every
//! committed ONNX CNN and the residual CNN) on the engine array against
//! Baseline A's measured rows, and spec/engine/BATTERY.md, their committed
//! render; App 2's `PidQ15::step` on Recant-Core joins it in the Tier 2
//! AUV test ([`check_with_auv`]). The radio (`apps_battery_radio`) and the
//! EXCH-RAM standing hold (`apps_battery_hold`, from the stage-2 set's own
//! `memory`) are checked on the same events.

use recant_cli::apps_auv::Tick;
use recant_cli::apps_battery::{
    self, Event, NOT_PRICED, STREAM_ADC_SAMPLES, STREAM_APP, STREAM_PAYLOAD_BYTES, VIB_APP,
};
use recant_cli::apps_battery_ekf::{self, STREAM_PES, STREAM_STEPS};
use recant_cli::apps_battery_hold::{self, KIB_BITS, WORKING_KIB, cap_kib, held_j, stopped_j};
use recant_cli::apps_battery_md::{self, apps};
use recant_cli::apps_battery_nvm::{FRAME_HEADER_BYTES, MISSION_YEARS, NVMS};
use recant_cli::apps_battery_power::{
    CR2032, DUTY_HZ, HARVESTERS, SYSTEM, Status, System, Wake, YEAR_S,
};
use recant_cli::apps_battery_radio::{self as radio, CONTRAST_HZ, RADIO, piezo, txs};
use recant_cli::apps_battery_report;
use recant_engine::apps_report::{ONNX_MODELS, ONNX_RESIDUAL};
use recant_engine::apps_vib::Inference;
use recant_engine::baseline::Baseline;
use recant_engine::ledger::Mode;
use recant_engine::prices::{Prices, Tables};
use recant_engine::{apps_grid, apps_vib, cases};

/// spec/engine/BATTERY.md as committed.
const BATTERY_MD: &str = include_str!("../../../../spec/engine/BATTERY.md");

type Engine = Result<Vec<Event>, String>;

static ENGINE: recant_meter::Once<Engine> = recant_meter::Once::new();

fn prices() -> Vec<Prices> {
    Prices::all(&Tables::committed().expect("tables")).expect("prices")
}

/// The live engine apps' events, run once for the binary.
fn events() -> Vec<Event> {
    ENGINE
        .get_or_init(|| apps_battery::engine(&prices()))
        .clone()
        .expect("the engine apps")
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
}

/// Each event is its app's own rows and tank, against the cheapest
/// Baseline A sum, with its set's label.
#[test]
fn battery_events_are_the_live_engine_apps_against_baseline_a() {
    let p = prices();
    let ev = events();
    let (app1, rest) = ev.split_at(p.len());
    let (app2, app3) = rest.split_at(p.len());
    assert!(app2.iter().all(|e| e.app == STREAM_APP), "{app2:?}");
    assert_eq!(app3.len(), 4 * p.len());
    let nets: Vec<&str> = ONNX_MODELS.iter().map(|m| m.0).collect();
    for (i, want) in ["`qcnn`"].into_iter().chain(nets).enumerate() {
        for e in &app3[i * p.len()..(i + 1) * p.len()] {
            assert!(e.app.contains(want), "{want}: {}", e.app);
        }
    }
    let resnet = &app3[3 * p.len()..];
    assert_eq!(ONNX_RESIDUAL.0, "digits_resnet1d_qdq.onnx");
    for (e, q) in resnet.iter().zip(&p) {
        assert_eq!(e.app, "App 3 on `digits_resnet1d_qdq.onnx` (#48, #986)");
        assert_eq!(e.set, q.name);
        assert_eq!(e.rows, Mode::ALL.len() * q.etas().len());
        assert!(e.source.contains("another network [I]"), "{e:?}");
    }
    let cs = cases::all().expect("the report kernels");
    let grid = apps_grid::rows(&cs, &p).expect("App 1 rows");
    let tank = apps_grid::tank(&cs, &p).expect("App 1 tank");
    let a1 = apps_grid::baseline_sums().expect("App 1 sums");
    let a3 = apps_vib::baseline_sums().expect("App 3 sums");
    let min = |s: &[(Vec<&str>, f64)]| s.iter().map(|x| x.1).fold(f64::INFINITY, f64::min);
    for (e, q) in app1.iter().zip(&p) {
        assert_eq!(
            (e.set.as_str(), e.label.clone()),
            (q.name.as_str(), q.label())
        );
        let rs: Vec<_> = grid.iter().filter(|r| r.set == q.name).collect();
        assert_eq!(e.rows, rs.len());
        // Recant's side includes the harmonic detector, Baseline A's
        // (`apps_grid::BASELINED`) cannot: disclosed, conservative.
        assert!(e.unit.contains("harmonic detector"), "{e:?}");
        assert!(
            e.source.contains("conservative against Recant [I]"),
            "{e:?}"
        );
        let mut lo = f64::INFINITY;
        for r in &rs {
            let k = tank.iter().find(|k| k.set == r.set && k.mode == r.mode);
            lo = lo.min(r.energy_j.0 + k.expect("its tank").burst_j);
        }
        assert_eq!(e.recant_j.0, lo);
        assert!(close(e.baseline_j, min(&a1)), "{e:?}");
        assert!(e.recant_s > 0.0 && e.baseline_s > 0.0);
    }
    let inf = Inference::run(&cs).expect("App 3 inference");
    for e in app3 {
        assert!(close(e.baseline_j, min(&a3)), "{e:?}");
        assert!(e.frame_bytes > FRAME_HEADER_BYTES);
    }
    assert_eq!(
        app3[0].frame_bytes,
        FRAME_HEADER_BYTES + inf.logits.len() as u32
    );
    for e in &ev {
        assert_eq!(e.label, crate::support::want_label(&e.set));
        assert!(0.0 < e.recant_j.0 && e.recant_j.0 <= e.recant_j.1, "{e:?}");
    }
}

/// App 2's stream: every run line of `ekf_1d_q16.rc` maps onto 4 PEs and
/// is checked there and back; each event is the envelope of the records'
/// ledger rows plus the burst tank, against `ekf_q16` × 12 / 8, labelled
/// another filter [I].
#[test]
fn battery_stream_is_ekf_1d_q16_on_four_pes_against_ekf_q16() {
    let p = prices();
    let s = apps_battery_ekf::run().expect("App 2's stream");
    assert_eq!((s.records, s.pes, s.forward.len()), (5, STREAM_PES, 5));
    assert!(
        s.forward
            .iter()
            .all(|k| k.cycles == s.cycles && s.cycles > 0)
    );
    let tank = s.tank(&p).expect("its tank");
    let rows = s.rows(&p);
    let a = Baseline::row(recant_energy::BASELINE_A_TSV, "ekf_q16").expect("ekf_q16");
    let k = STREAM_STEPS as f64 / 8.0;
    let ev: Vec<Event> = events()
        .into_iter()
        .filter(|e| e.app == STREAM_APP)
        .collect();
    assert_eq!(ev.len(), p.len());
    for (e, q) in ev.iter().zip(&p) {
        assert_eq!(
            (e.set.as_str(), e.label.clone()),
            (q.name.as_str(), q.label())
        );
        let mut lo = f64::INFINITY;
        let mut n = 0;
        for (set, mode, j) in rows.iter().filter(|r| r.0 == q.name) {
            let t = tank.iter().find(|t| t.set == *set && t.mode == *mode);
            lo = lo.min(j.0 + t.expect("its tank").burst_j);
            assert!(0.0 < j.0 && j.0 <= j.1, "{j:?}");
            n += 1;
        }
        assert_eq!((e.rows, e.recant_j.0), (n, lo));
        assert!(close(e.baseline_j, a.energy * k), "{e:?}");
        assert!(close(e.baseline_s, a.seconds() * k), "{e:?}");
        assert_eq!(e.adc_samples, STREAM_ADC_SAMPLES);
        assert_eq!(e.frame_bytes, FRAME_HEADER_BYTES + STREAM_PAYLOAD_BYTES);
        assert!(e.baseline.contains("another filter [I]"), "{}", e.baseline);
        assert!(e.ratio().1 < 1.0, "{e:?}");
    }
    assert!(NOT_PRICED.contains("`EkfQ16`, another filter [I]"));
    check_invariants(&ev);
}

/// spec/engine/BATTERY.md is the live render, byte for byte, of every
/// engine app's events; it carries App 2's stream per step and the labels.
#[test]
fn battery_md_is_the_committed_live_render() {
    let md = apps_battery_report::render().expect("BATTERY.md");
    assert_eq!(md, BATTERY_MD, "spec/engine/BATTERY.md is stale");
    let p = prices();
    let ev = events();
    assert_eq!(apps_battery_report::markdown(&p, &ev), md);
    assert!(md.starts_with("<!-- GENERATED from crates/recant-cli by recant-battery-report"));
    assert!(md.contains("## App 2 on the engine: per stream and per step"));
    for q in &p {
        assert!(md.contains(&format!("- `{}`: {}", q.name, q.label())));
    }
    assert!(md.contains("digits_resnet1d_qdq.onnx"));
    check_markdown(&md, &ev);
    let hold = md
        .find("## EXCH-RAM standing hold against App 3's window [SIM on I]")
        .expect("the hold section");
    assert_eq!(
        &md[hold..],
        apps_battery_hold::section(&p, &ev).trim_start()
    );
    for want in [
        "#### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))",
        "Hold 477.6..1965.7 aJ per held bit per cycle",
        "App 3 window: 25009 cycles (busy and ring-up) = 2.5009 ms at 10 MHz",
        "| 64 | 524288 | 6262.2..25774.6 | 2.752..182.471 | 2.504..10.306 |",
        "must stop its idle sub-columns (#301)",
    ] {
        assert!(md[hold..].contains(want), "{want}");
    }
    assert!(!md[hold..].contains("#### stage2-1MHz"));
    assert_eq!(
        table_rows(&md[hold..], "#### stage2-10MHz"),
        WORKING_KIB.len()
    );
}

/// The shared overhead puts the system ratio strictly between the compute
/// ratio and 1, nearer 1 the larger it is; with none it is the compute
/// ratio.
fn amdahl(ev: &[Event]) {
    for e in ev {
        for hz in DUTY_HZ {
            for j in [e.recant_j.0, e.recant_j.1] {
                let c = j / e.baseline_j;
                let s = SYSTEM.ratio(j, e.baseline_j, e.adc_samples, hz);
                assert!(
                    (c < s && s < 1.0) || (1.0 < s && s < c),
                    "{e:?} {hz}: {c} {s}"
                );
                let mut gap = (s - 1.0).abs();
                for k in 1..=6 {
                    let x = 10f64.powi(k);
                    let w = Wake {
                        wake_j: SYSTEM.wake.wake_j * x,
                        adc_sample_j: SYSTEM.wake.adc_sample_j * x,
                        io_j: SYSTEM.wake.io_j * x,
                        sleep_w: SYSTEM.wake.sleep_w,
                    };
                    let sys = System { wake: w, ..SYSTEM };
                    let g = (sys.ratio(j, e.baseline_j, e.adc_samples, hz) - 1.0).abs();
                    assert!(g < gap, "{e:?} {hz} ×{x}");
                    gap = g;
                }
                assert!(gap < 1e-3 * (c - 1.0).abs(), "{e:?} {hz}: {gap}");
                let bare = System {
                    wake: Wake {
                        wake_j: 0.0,
                        adc_sample_j: 0.0,
                        io_j: 0.0,
                        sleep_w: 0.0,
                    },
                    ..SYSTEM
                };
                assert!(close(bare.ratio(j, e.baseline_j, e.adc_samples, hz), c));
            }
        }
    }
}

/// Lifetime falls as the rate rises and grows with the harvest; a
/// self-powered node lasts its shelf life.
fn lifetime(ev: &[Event]) {
    assert_eq!(CR2032.energy_j(), 2430.0);
    let shelf = CR2032.shelf_years * YEAR_S;
    for e in ev {
        for j in [e.recant_j.0, e.recant_j.1, e.baseline_j] {
            for h in HARVESTERS {
                let t: Vec<f64> = DUTY_HZ
                    .iter()
                    .map(|&hz| SYSTEM.lifetime_s(SYSTEM.load_w(j, e.adc_samples, hz), h.watts))
                    .collect();
                assert!(
                    t.windows(2).all(|w| w[0] >= w[1]),
                    "{e:?} {}: {t:?}",
                    h.name
                );
                assert!(t.iter().all(|&x| 0.0 < x && x <= shelf));
            }
            for hz in DUTY_HZ {
                let load = SYSTEM.load_w(j, e.adc_samples, hz);
                let t: Vec<f64> = HARVESTERS
                    .iter()
                    .map(|h| SYSTEM.lifetime_s(load, h.watts))
                    .collect();
                assert!(t.windows(2).all(|w| w[0] <= w[1]), "{e:?} {hz}: {t:?}");
                let alone = CR2032.energy_j() / (load + CR2032.self_discharge_w());
                assert!(close(t[0], alone.min(shelf)), "{e:?} {hz}");
                for h in HARVESTERS.iter().filter(|h| h.watts >= load) {
                    assert_eq!(SYSTEM.lifetime_s(load, h.watts), shelf);
                }
            }
        }
    }
}

/// At the break-even rate the load is the harvest exactly: self-powered at
/// it, battery-limited just past it; the cheaper event carries the higher
/// rate.
fn neutral(ev: &[Event]) {
    for e in ev {
        for h in HARVESTERS.iter().filter(|h| h.watts > SYSTEM.wake.sleep_w) {
            let f = |j: f64| SYSTEM.neutral_hz(j, e.adc_samples, h.watts);
            for (j, active) in [
                (e.recant_j.0, e.recant_s),
                (e.recant_j.1, e.recant_s),
                (e.baseline_j, e.baseline_s),
            ] {
                let hz = f(j);
                assert!(hz > 0.0);
                assert!(close(SYSTEM.load_w(j, e.adc_samples, hz), h.watts), "{e:?}");
                let st = |hz| SYSTEM.status(j, active, e.adc_samples, hz, h.watts);
                if hz * active <= 1.0 {
                    assert_eq!(st(hz * (1.0 - 1e-9)), Status::SelfPowered);
                    assert_eq!(st(hz * (1.0 + 1e-9)), Status::BatteryLimited);
                } else {
                    assert_eq!(st(hz), Status::Infeasible);
                }
            }
            let (lo, hi, a) = (f(e.recant_j.1), f(e.recant_j.0), f(e.baseline_j));
            assert!(lo <= hi);
            assert_eq!(e.recant_j.1 < e.baseline_j, lo > a, "{e:?}");
        }
        assert_eq!(SYSTEM.neutral_hz(e.baseline_j, e.adc_samples, 0.0), 0.0);
    }
}

/// Wear-out grows with endurance per page: NOR Flash fails where ReRAM or
/// MRAM / FRAM pass, and every class fails or passes in rate order.
fn nvm(ev: &[Event]) {
    let mut flash_fails_reram_passes = false;
    for e in apps(ev) {
        let f = e.frame_bytes;
        for hz in DUTY_HZ {
            let y: Vec<f64> = NVMS.iter().map(|n| n.years_to_wearout(f, hz)).collect();
            assert!(y.windows(2).all(|w| w[0] < w[1]), "{}: {y:?}", e.app);
            for n in NVMS {
                let pages = f64::from(f.div_ceil(n.page_bytes));
                assert!(close(n.writes_per_year(f, hz), hz * YEAR_S * pages));
            }
            for m in MISSION_YEARS {
                let p: Vec<bool> = NVMS.iter().map(|n| n.passes(f, hz, m)).collect();
                assert!(p.windows(2).all(|w| !w[0] || w[1]), "{} {hz} {m}", e.app);
                flash_fails_reram_passes |= !p[0] && p[1];
            }
            assert!(NVMS[2].passes(f, hz, MISSION_YEARS[1]), "{} {hz}", e.app);
        }
        let top = DUTY_HZ[DUTY_HZ.len() - 1];
        assert!(!NVMS[0].passes(f, top, MISSION_YEARS[0]), "{}", e.app);
        let y: Vec<f64> = DUTY_HZ
            .iter()
            .map(|&hz| NVMS[0].years_to_wearout(f, hz))
            .collect();
        assert!(y.windows(2).all(|w| w[0] > w[1]));
    }
    assert!(flash_fails_reram_passes);
}

/// Every system invariant on the events `ev`.
fn check_invariants(ev: &[Event]) {
    amdahl(ev);
    lifetime(ev);
    neutral(ev);
    nvm(ev);
}

#[test]
fn battery_system_ratio_obeys_amdahl() {
    amdahl(&events());
}

#[test]
fn battery_lifetime_is_monotone_in_rate_and_harvest() {
    lifetime(&events());
}

#[test]
fn battery_neutral_rate_is_exactly_where_load_meets_harvest() {
    neutral(&events());
}

#[test]
fn battery_nvm_endurance_passes_and_fails_by_class_and_rate() {
    nvm(&events());
}

fn check_markdown(md: &str, ev: &[Event]) {
    for want in [
        "## App 4: system_battery_analyzer (#54)",
        NOT_PRICED,
        "### The system [I]",
        "### Compute per event",
        "### Amdahl: compute-only against whole-system ratio",
        "### CR2032 lifetime",
        "### Energy-neutral break-even",
        "### Tier-2 NVM write endurance",
        "2430.0 J usable",
        "0.770 µW",
        "SELF-POWERED",
        "BATTERY-LIMITED",
        "PASS",
        "FAIL",
        "radio / RF transmission",
        "outside the Radio TX section",
        "### Radio TX [I]",
        "14..32 nJ per payload bit [I]",
        "LOWER BOUND",
        "#### Frame size against the advantage",
        "#### Per event",
        "#### Radio-inclusive system by rate",
        "DC-DC converter",
        "harvester intermittency",
    ] {
        assert!(md.contains(want), "{want}:\n{md}");
    }
    for h in HARVESTERS {
        assert!(md.contains(h.name), "{}", h.name);
    }
    for e in ev {
        assert!(md.contains(&e.label) && md.contains(&e.app), "{e:?}");
    }
    let lines = |head: &str| table_rows(md, head);
    let n = DUTY_HZ.len() * ev.len();
    assert_eq!(lines("### Amdahl"), n);
    assert_eq!(lines("### CR2032 lifetime"), n * HARVESTERS.len());
    assert_eq!(
        lines("#### Frame size against the advantage"),
        2 * apps(ev).len()
    );
    assert_eq!(lines("#### Per event"), 2 * ev.len());
    assert_eq!(lines("#### Radio-inclusive system by rate"), 2 * n);
    for e in ev {
        assert!(md.contains(&e.label), "{}", e.label);
    }
    assert!(md.contains("CALIBRATED (stage2-10MHz") && md.contains("UNCALIBRATED (stage2-1MHz"));
}

/// The rows of the first table after `head` in `md`.
fn table_rows(md: &str, head: &str) -> usize {
    let at = md.find(head).expect(head);
    md[at..]
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .skip(2)
        .take_while(|l| l.starts_with('|'))
        .count()
}

/// The section carries the system, every table, the labels and every
/// boundary not priced.
#[test]
fn battery_markdown_carries_provenance_and_not_priced() {
    let ev = events();
    let md = apps_battery_md::markdown(&SYSTEM, &ev);
    check_markdown(&md, &ev);
    println!("{md}");
}

/// App 4 for App 2 (the Tier 2 AUV test's checked `tick`): its events are
/// the tick's rows and tank against Baseline A's `pid` / 32, with the
/// core-model sets' labels, and [`apps_battery::render_auv`] renders them.
pub fn check_with_auv(tick: &Tick) {
    use recant_cli::{apps_auv, apps_auv_tank};
    use recant_core_model::energy::{Prices as CorePrices, Tables as CoreTables};
    let ct = CoreTables::committed().expect("the core tables");
    let cp = CorePrices::all(&ct).expect("the core prices");
    let rows = apps_auv::rows(tick, &ct, &cp).expect("App 2 rows");
    let tank = apps_auv_tank::tank(tick, &cp).expect("App 2 tank");
    let ev = apps_battery::auv(&rows, &tank, &ct, &cp).expect("App 2 events");
    let (pid_a, _) = apps_auv::baseline(&ct).expect("Baseline A per tick");
    assert_eq!(ev.len(), cp.len());
    for (e, p) in ev.iter().zip(&cp) {
        assert_eq!(e.label, p.label());
        assert_eq!(e.label, crate::support::want_label(&p.name));
        assert_eq!(e.baseline_j, pid_a);
        let k = tank.iter().find(|k| k.set == p.name).expect("its tank");
        let rs: Vec<_> = rows.iter().filter(|r| r.set == p.name).collect();
        let lo = rs.iter().map(|r| r.core.0).fold(f64::INFINITY, f64::min);
        let hi = rs
            .iter()
            .map(|r| r.core.1.max(r.restated.1))
            .fold(0.0, f64::max);
        assert_eq!(e.rows, rs.len());
        assert_eq!(e.recant_j, (lo + k.burst_j, hi + k.burst_j));
        assert_eq!(e.recant_s, (k.busy_cycles + k.startup_cycles) / p.hz);
    }
    check_invariants(&ev);
    let md = apps_battery::render_auv(tick).expect("App 4's App 2 section");
    assert_eq!(md, apps_battery_md::markdown(&SYSTEM, &ev));
    check_markdown(&md, &ev);
    println!("{md}");
}

/// The event of `app` at set `set`.
fn event<'a>(ev: &'a [Event], app: &str, set: &str) -> &'a Event {
    ev.iter()
        .find(|e| e.app.starts_with(app) && e.set == set)
        .unwrap_or_else(|| panic!("{app} at {set}"))
}

/// The radio is 14..32 nJ per payload bit [I] on each app's own frame:
/// App 1's 126-byte frame, App 2's 104-byte stream, App 3's 12-byte
/// verdict, and every raw frame of 8 + 2 bytes per ADC sample.
#[test]
fn battery_radio_prices_each_apps_own_frame() {
    assert_eq!(RADIO.j_per_bit, (14e-9, 32e-9));
    let ev = events();
    let a1 = event(&ev, "App 1", "stage2-10MHz");
    let a2 = event(&ev, STREAM_APP, "stage2-10MHz");
    let a3 = event(&ev, VIB_APP, "stage2-10MHz");
    let bytes = |e: &Event| txs(e).map(|t| t.bytes);
    assert_eq!(bytes(a1), [126, 136]);
    assert_eq!(bytes(a2), [104, 32]);
    assert_eq!(bytes(a3), [12, 136]);
    let (lo, hi) = RADIO.energy_j(126);
    assert!(close(lo, 1008.0 * 14e-9) && close(hi, 1008.0 * 32e-9));
    let (lo, hi) = RADIO.energy_j(12);
    assert!(close(lo, 1344e-9) && close(hi, 3072e-9));
    for e in &ev {
        for t in txs(e) {
            let x = RADIO.energy_j(t.bytes);
            assert!(close(x.1 / x.0, 32.0 / 14.0), "{e:?}");
            assert!(t.bytes > FRAME_HEADER_BYTES, "{e:?}");
        }
    }
}

/// The radio is the same on both sides: it pulls every system ratio
/// toward 1, shortens every lifetime and lowers every neutral rate; with
/// no radio energy the ratio is the existing system ratio.
#[test]
fn battery_radio_moves_the_system_toward_one() {
    let h = piezo();
    assert_eq!((h.name, h.watts), ("piezo vibration", 50e-6));
    for e in &events() {
        for hz in DUTY_HZ {
            let bare = radio::ratio(&SYSTEM, e, (0.0, 0.0), hz);
            let r = |j: f64| SYSTEM.ratio(j, e.baseline_j, e.adc_samples, hz);
            assert!(close(bare.0, r(e.recant_j.0).min(r(e.recant_j.1))), "{e:?}");
            assert!(close(bare.1, r(e.recant_j.0).max(r(e.recant_j.1))), "{e:?}");
            for t in txs(e) {
                let x = RADIO.energy_j(t.bytes);
                let with = radio::ratio(&SYSTEM, e, x, hz);
                assert!(with.0 <= with.1, "{e:?}");
                for (b, w) in [(bare.0, with.0), (bare.1, with.1)] {
                    assert!((w - 1.0).abs() < (b - 1.0).abs(), "{e:?} {hz} {t:?}");
                }
                for j in [e.recant_j.0, e.recant_j.1, e.baseline_j] {
                    for xj in [x.0, x.1] {
                        let life =
                            |c: f64| SYSTEM.lifetime_s(SYSTEM.load_w(c, e.adc_samples, hz), 0.0);
                        assert!(life(j + xj) <= life(j), "{e:?}");
                        let f = |c: f64| SYSTEM.neutral_hz(c, e.adc_samples, h.watts);
                        assert!(f(j + xj) < f(j), "{e:?}");
                    }
                }
            }
        }
    }
}

/// App 1's 126-byte frame swamps its compute: with the radio its system
/// ratio is near 1 at 10 and 100 Hz. App 3's 12-byte verdict (its max
/// pooling priced on the array since #48) keeps a strong advantage there, and sending App 3's raw frame instead loses
/// most of it.
#[test]
fn battery_radio_verdict_keeps_app3_advantage_where_app1_frame_loses_it() {
    let ev = events();
    let a1 = event(&ev, "App 1", "stage2-10MHz");
    let a3 = event(&ev, VIB_APP, "stage2-10MHz");
    let [frame1, _] = txs(a1).map(|t| RADIO.energy_j(t.bytes));
    let [verdict, raw] = txs(a3).map(|t| RADIO.energy_j(t.bytes));
    assert_eq!(CONTRAST_HZ, [10.0, 100.0]);
    for hz in CONTRAST_HZ {
        let one = radio::ratio(&SYSTEM, a1, frame1, hz);
        let three = radio::ratio(&SYSTEM, a3, verdict, hz);
        let three_raw = radio::ratio(&SYSTEM, a3, raw, hz);
        assert!(0.94 < one.0 && one.1 < 1.0, "App 1 at {hz}: {one:?}");
        assert!(radio::ratio(&SYSTEM, a1, (0.0, 0.0), hz).0 < 0.37, "{hz}");
        assert!(0.15 < three.0 && three.1 < 0.42, "App 3 at {hz}: {three:?}");
        assert!(
            0.60 < three_raw.0 && three_raw.1 < 0.82,
            "{hz}: {three_raw:?}"
        );
        assert!(three.1 < 0.45 * one.0, "{hz}: {three:?} {one:?}");
        let years = |e: &Event, j: f64, x: f64| {
            SYSTEM.lifetime_s(SYSTEM.load_w(j + x, e.adc_samples, hz), 0.0) / YEAR_S
        };
        let gain3 = years(a3, a3.recant_j.1, verdict.1) / years(a3, a3.baseline_j, verdict.1);
        let gain1 = years(a1, a1.recant_j.0, frame1.0) / years(a1, a1.baseline_j, frame1.0);
        assert!(gain3 > 2.3 && gain1 < 1.07, "{hz}: {gain3} {gain1}");
    }
}

/// The standing hold is the stage-2 set's own: the `memory` of
/// `calibrate::pick` at the 10 MHz pick, 477.6..1965.7 aJ per held bit
/// and cycle as the set's `omitted` line states; the 1 MHz pick has none.
#[test]
fn battery_hold_is_the_stage2_sets_omitted_standing_hold() {
    let t = Tables::committed().expect("tables");
    for p in prices() {
        let m =
            recant_energy::calibrate::pick(&t.inputs(), p.hz, recant_energy::calibrate::TYPICAL)
                .expect("pick")
                .memory;
        assert_eq!(p.memory, m, "{}", p.name);
        let omitted = p.params.omitted.as_deref().expect("omitted");
        match &p.memory {
            Some(w) => {
                assert_eq!(p.name, "stage2-10MHz");
                let want = format!(
                    "{:.1}..{:.1} aJ per held bit",
                    w.hold.0 * 1e18,
                    w.hold.1 * 1e18
                );
                assert!(omitted.contains(&want), "{omitted}");
                assert_eq!(want, "477.6..1965.7 aJ per held bit");
                assert!(recant_energy::DEFAULT.contains(&want));
            }
            None => assert_eq!(p.name, "stage2-1MHz"),
        }
    }
}

/// Held unstopped through App 3's 25009-cycle window (its max pooling on
/// the array since #48), 64 KiB costs more
/// than App 3's whole compute and draws 2.5..10.3 mW at 10 MHz; held
/// stopped (#301) it costs less than the compute's low end. The caps are
/// a few KiB.
#[test]
fn battery_hold_caps_unstopped_sram_to_a_few_kib() {
    let ev = events();
    let p = prices()
        .into_iter()
        .find(|p| p.memory.is_some())
        .expect("a bank pick");
    let h = p.memory.as_ref().expect("memory").hold;
    let e = event(&ev, VIB_APP, &p.name);
    let n = apps_battery_hold::window(&p, e);
    assert_eq!(n, 25009.0);
    for kib in WORKING_KIB {
        let bits = f64::from(kib) * KIB_BITS;
        let held = held_j(h, bits, n);
        assert!(close(held.0, bits * h.0 * n) && close(held.1, bits * h.1 * n));
        let r = &p.restart;
        let stopped = stopped_j(&p, bits, n);
        assert!(close(
            stopped,
            bits * (r.stopped * n + r.restart + r.switches)
        ));
        assert!(stopped < held.0 / 300.0, "{kib}");
    }
    let bits = 64.0 * KIB_BITS;
    let mw = held_j(h, bits, p.hz);
    assert!((2.50e-3..2.51e-3).contains(&mw.0) && (10.30e-3..10.31e-3).contains(&mw.1));
    assert!(held_j(h, bits, n).0 > e.recant_j.1);
    assert!(stopped_j(&p, bits, n) < e.recant_j.0);
    let window = cap_kib(h, e.recant_j, n);
    assert!(close(held_j(h, window.0 * KIB_BITS, n).1, e.recant_j.0));
    assert!(window.0 < 1.0 && window.1 < 32.0, "{window:?}");
    let w = piezo().watts;
    let cont = cap_kib(h, (w, w), p.hz);
    assert!(close(held_j(h, cont.1 * KIB_BITS, p.hz).0, w));
    assert!(cont.0 < 0.5 && cont.1 < 2.0, "{cont:?}");
}
