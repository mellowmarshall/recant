//! The tank-load trace on the report's real kernels: the ballast fills
//! every cycle to the peak, its plan is `Ballast::plan`'s, the operation
//! stages are the ledger's SE, and `--tank-trace` writes the TSV.

use recant_engine::cases;
use recant_engine::ledger::{Mode, Shape, issued_se};
use recant_engine::stages::pe_cycle_se;
use recant_engine::tank_trace::{self, PHASES, header};
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};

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
    assert_eq!(lines.next(), Some(header().as_str()));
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
