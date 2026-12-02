//! The tank-load trace on the report's real kernels: the ballast fills
//! every cycle to the peak, its plan is `Ballast::plan`'s, the operation
//! stages are the ledger's SE, and `--tank-trace` writes the TSV.

use recant_energy::WORD_BITS;
use recant_engine::cases;
use recant_engine::config::{Config, SegmentBuilder, Topology};
use recant_engine::counters::crossing;
use recant_engine::ledger::{Mode, Shape, issued_se};
use recant_engine::op::{Class, Dir, Op, Reg};
use recant_engine::stages::{pe_cycle_se, se, unit_se};
use recant_engine::tank_trace;
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::tank_schema::{PHASES, tank_trace_header};

#[test]
fn ballast_fills_every_cycle_to_the_peak() {
    for c in cases::all().expect("cases") {
        let cfg = c.run.engine.array().config();
        for mode in Mode::ALL {
            let t = tank_trace::rows(cfg, mode).expect("trace");
            let peak = t.peak_f();
            assert!(t.rows.len() as u64 >= cfg.cycles(), "{}", c.name);
            for r in &t.rows {
                let sum = r.data_f + r.ballast_f;
                assert!(
                    (sum / peak - 1.0).abs() < 1e-9,
                    "{} cycle {}",
                    c.name,
                    r.cycle
                );
            }
            let data: Vec<f64> = t.rows.iter().map(|r| r.data_f).collect();
            let plan = Ballast::plan(Some(BALLAST), &data, &t.stage, t.vdd);
            assert_eq!(plan.bits, t.bits, "{}", c.name);
            let enable: Vec<f64> = t.rows.iter().map(|r| r.enable_j).collect();
            assert_eq!(plan.enable, enable, "{}", c.name);
        }
    }
}

#[test]
fn operation_stages_are_the_ledger_se() {
    for c in cases::all().expect("cases") {
        let cfg = c.run.engine.array().config();
        let k = c.run.engine.counters();
        let s = Shape::of(cfg);
        let gated = tank_trace::rows(cfg, Mode::Gated).expect("trace");
        let total: f64 = gated.rows.iter().flat_map(|r| r.op_stages).sum();
        let want = issued_se(&k.forward) as f64;
        assert!((total - want).abs() <= 1e-6 * want.max(1.0), "{}", c.name);
        let clocked = tank_trace::rows(cfg, Mode::Clocked).expect("trace");
        for r in &clocked.rows {
            let per: f64 = r.op_stages.iter().sum();
            let want = (s.pes * pe_cycle_se()) as f64;
            assert!((per / want - 1.0).abs() < 1e-12, "{}", c.name);
        }
        assert!(gated.peak_f() < clocked.peak_f(), "{}", c.name);
    }
}

/// PE 0 sends east in cycle 0, PE 1 receives in cycle 1, PE 0 takes a
/// port word in cycle 2: one move of each crossing, on PE 0 alone.
fn moves() -> Config {
    let t = Topology::DEFAULT;
    let (dir, _) = t.first_port(0).expect("PE 0 has a port");
    let mut seg = SegmentBuilder::new(t.pes());
    let send = Op::Send {
        dir: Dir::E,
        s: Reg::r(1),
    };
    seg.place(0, 0, send);
    seg.place(
        1,
        1,
        Op::Recv {
            d: Reg::r(2),
            dir: Dir::W,
        },
    );
    seg.place(0, 2, Op::Recv { d: Reg::r(3), dir });
    let mut cfg = Config::new(t);
    cfg.segments.push(seg.finish(1));
    cfg
}

#[test]
fn no_phase_of_a_move_carries_more_than_a_word() {
    let cfg = moves();
    let t = tank_trace::rows(&cfg, Mode::Gated).expect("trace");
    let phases: Vec<f64> = t.rows.iter().flat_map(|r| r.op_stages).collect();
    assert!(phases.iter().all(|&x| x <= WORD_BITS as f64), "{phases:?}");
    // the send and the port word: 2 ticks of a word each, the receive none
    let loaded: Vec<f64> = phases.iter().copied().filter(|&x| x > 0.0).collect();
    assert_eq!(loaded, [WORD_BITS as f64; 4]);
    // every move of every kernel, and the Clocked move unit
    let mut seen = 0;
    for c in cases::all().expect("cases") {
        let cfg = c.run.engine.array().config();
        for cycle in 0..cfg.cycles() {
            let slot = cfg.slot_at(cycle).expect("slot");
            for (pe, &op) in slot.iter().enumerate() {
                if op.class() != Class::Move {
                    continue;
                }
                let n = se(Class::Move, crossing(&cfg.topo, pe, op));
                let k = tank_trace::ticks(Class::Move, n).expect("whole words");
                assert!(k == 0 || n / k == WORD_BITS, "{} cycle {cycle}", c.name);
                seen += 1;
            }
        }
    }
    assert!(seen > 0);
    let unit = unit_se(Class::Move).expect("move unit");
    assert_eq!(
        unit / tank_trace::ticks(Class::Move, unit).expect("words"),
        WORD_BITS
    );
    assert!(tank_trace::ticks(Class::Move, WORD_BITS + 1).is_err());
}

#[test]
fn tank_trace_flag_writes_the_tsv() {
    let dir = std::env::temp_dir().join(format!("recant-engine-trace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let out = dir.join("crc32.tsv");
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_recant-engine-report"))
        .args(["--tank-trace", "crc32"])
        .arg(&out)
        .status()
        .expect("runs");
    let text = std::fs::read_to_string(&out);
    std::fs::remove_dir_all(&dir).expect("clean up");
    assert!(status.success());
    let text = text.expect("written");
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(tank_trace_header().as_str()));
    let c = cases::all()
        .expect("cases")
        .into_iter()
        .find(|c| c.key == "crc32")
        .expect("crc32");
    let t = tank_trace::rows(c.run.engine.array().config(), Mode::Gated).expect("trace");
    let rows: Vec<&str> = lines.collect();
    assert_eq!(rows.len(), t.rows.len());
    for (line, r) in rows.iter().zip(&t.rows) {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), PHASES + 5);
        assert_eq!(f[0].parse::<u64>().unwrap(), r.cycle);
        let data: f64 = f[PHASES + 2].parse().unwrap();
        assert_eq!(data, r.data_f);
    }
}

#[test]
fn cases_one_matches_all_and_refuses_unknown() {
    assert!(cases::one("no-such-kernel").expect("ok").is_none());
    let single = cases::one("chacha20-qr")
        .expect("runs")
        .expect("chacha20-qr");
    let t_one = tank_trace::rows(single.run.engine.array().config(), Mode::Gated).expect("trace");
    let full = cases::all()
        .expect("all")
        .into_iter()
        .find(|c| c.key == "chacha20-qr")
        .expect("chacha20-qr");
    let t_all = tank_trace::rows(full.run.engine.array().config(), Mode::Gated).expect("trace");
    assert_eq!(t_one.tsv(), t_all.tsv());
}
