//! Real firmware inputs and scoped kernels with matched Baseline A units.

mod checks;

use crate::support::{chacha, chacha_reg, chacha_reg_src, core, crc_table, timing};
use crate::trace::json;
use recant_ast::runs::{Outcome, runs};
use recant_backend::Compiled;
use recant_core_model::energy::{Baseline, Gating, Hold, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::front_measured::{FrontPrices, MeasuredLedger};
use recant_core_model::workload_suite::{
    ETAS, LegReport, PipelineMode, Workload, WorkloadReport, run_workload_suite,
};
use recant_emu::machine::{Dir, Machine, Trap};
use recant_mir::{lower::lower_contracted, wf};

fn scoped(src: &str) -> (Compiled, Machine, Vec<u32>) {
    let parsed = recant_syntax::contracts::parse(src).unwrap();
    let (module, _) = lower_contracted(&parsed).unwrap();
    let run = runs(src).unwrap().remove(0);
    let Outcome::Ok(expected) = run.want else {
        panic!("expected a successful run")
    };
    let mem = run.start.len() - module.vars.len();
    let program = recant_backend::compile_mem(&wf::check(&module).unwrap(), mem as u32).unwrap();
    let initial = program.load(&run.start, Dir::Forward);
    (program, initial, expected)
}

fn example<'a>(name: &'a str, profile: &str, m: &'a Machine, basis: &'a str) -> Workload<'a> {
    let row = recant_baseline::system_report::workloads()
        .unwrap()
        .into_iter()
        .find(|p| p.name == profile)
        .unwrap();
    Workload {
        name,
        machines: std::slice::from_ref(m),
        baseline_a_j: Some(row.anchor.energy_per_op_j() * row.config.batch_ops as f64),
        baseline_basis: basis,
    }
}

#[test]
fn compiled_batches_match_goldens_and_both_front_ledgers() {
    let t = Tables::committed().unwrap();
    let module = crc_table::module();
    let crc = crc_table::compiled(&wf::check(&module).unwrap());
    let inputs = crc_table::baseline_inputs();
    let checksums: Vec<_> = inputs
        .iter()
        .map(|s| crc.load(&crc_table::store(&module, s, 0), Dir::Forward))
        .collect();

    let (key, counter, nonce, data) = chacha::baseline_a();
    let cipher = &chacha_reg::program().1;
    let blocks: Vec<_> = (0..data.len().div_ceil(64))
        .map(|i| {
            cipher.load(
                &chacha_reg_src::start(&key, counter + i as u32, &nonce),
                Dir::Forward,
            )
        })
        .collect();
    let arx = scoped(include_str!(
        "../../../../spec/lang/examples/scoped/with_feistel.rc"
    ));
    let fir = scoped(include_str!("../../../../spec/lang/examples/scoped/fir.rc"));
    let fft = scoped(include_str!(
        "../../../../spec/lang/examples/scoped/fft8_q15.rc"
    ));
    let jobs = [
        Workload {
            name: "crc32",
            machines: &checksums,
            baseline_a_j: Some(Baseline::crc32_table().unwrap().energy),
            baseline_basis: "Measured crc32_table, both messages",
        },
        example(
            "arx",
            "arx_feistel",
            &arx.1,
            "[I] Four Feistel rounds at the ChaCha20 quarter-round price",
        ),
        example("fir", "fir", &fir.1, "[I] Four MACs at the FIR tap price"),
        example(
            "fft8_q15",
            "fft8_q15",
            &fft.1,
            "[I] Twelve butterflies at the FFT butterfly price",
        ),
        Workload {
            name: "chacha20",
            machines: &blocks,
            baseline_a_j: Some(Baseline::of(&t, "chacha20").unwrap().energy),
            baseline_basis: "Measured ChaCha20 firmware, Recant computes both keystream blocks only",
        },
    ];
    let report = run_workload_suite(&jobs, 200_000, &ETAS).unwrap();
    assert_eq!(report.workloads.len(), jobs.len());
    for (i, m) in report.workloads[0].final_machines.iter().enumerate() {
        assert_eq!(
            crc.store(m)[0],
            recant_workloads::crc32::checksum(inputs[i])
        );
    }
    for (i, (program, _, expected)) in [&arx, &fir, &fft].into_iter().enumerate() {
        assert_eq!(
            program.store(&report.workloads[i + 1].final_machines[0]),
            *expected
        );
    }
    for (i, m) in report.workloads[4].final_machines.iter().enumerate() {
        assert_eq!(
            chacha_reg_src::keystream(&cipher.store(m)),
            recant_workloads::chacha20::block_words(&key, counter + i as u32, &nonce)
        );
    }

    let prices: Vec<_> = Prices::all(&t)
        .unwrap()
        .into_iter()
        .map(|p| {
            let fp = FrontPrices::at(&t, &p).unwrap();
            (p, fp)
        })
        .collect();
    for (job, w) in jobs.iter().zip(&report.workloads) {
        check_modes(job, w, &prices);
    }
    let text = report.to_json();
    assert_eq!(text, report.to_json());
    json::parse(&text).unwrap();
    let md = report.to_markdown();
    assert!(md.contains("CALIBRATED") && md.contains("[I] UNCALIBRATED"));
    println!("WORKLOAD_JSON {text}");
    println!("WORKLOAD_MARKDOWN\n{md}END_MARKDOWN");
}

fn check_modes(job: &Workload<'_>, w: &WorkloadReport, prices: &[(Prices, FrontPrices)]) {
    assert_eq!(w.name, job.name);
    assert_eq!(w.final_machines.len(), job.machines.len());
    assert_eq!(w.modes.len(), 4);
    for (mode, run) in PipelineMode::ALL.into_iter().zip(&w.modes) {
        assert_eq!(run.mode, mode);
        let mut reference = core(timing(), job.machines.to_vec(), mode.dual());
        for (index, l) in [&run.forward, &run.backward].into_iter().enumerate() {
            if index == 1 {
                for i in 0..job.machines.len() {
                    reference.set_dir(i, Dir::Backward).unwrap();
                }
            }
            reference.events = Default::default();
            reference.run(200_000, |_, _| {}).unwrap();
            let ev = &l.events;
            assert_eq!(*ev, reference.events);
            assert!(ev.retired > 0);
            assert_eq!(ev.retired, w.modes[0].forward.events.retired);
            assert_eq!(l.threads.len(), job.machines.len());
            for (i, th) in reference.threads.iter().enumerate() {
                assert_eq!(l.threads[i].trap, th.stop);
                if index == 0 {
                    assert_eq!(th.stop, Some(Trap::THalt));
                    assert_eq!(th.m, w.final_machines[i]);
                } else {
                    let mut restored = th.m.clone();
                    assert_eq!(restored.dir, Dir::Backward);
                    restored.dir = Dir::Forward;
                    assert_eq!(restored, job.machines[i]);
                }
            }
            assert_eq!(l.ipc, ev.retired as f64 / ev.cycles as f64);
            assert_eq!(l.active_issue_cycles, ev.retired - ev.bundles);
            assert_eq!(
                l.bundle_pct,
                100.0 * ev.bundles as f64 / (ev.retired - ev.bundles) as f64
            );
            assert_eq!(l.bundle_pct > 0.0, mode.dual());
            let touched: Vec<_> = reference.threads.iter().map(|t| t.touched).collect();
            let bits = Bits::of(&timing(), 32, &touched, job.machines[0].prog.len());
            let bits = crate::support::bits(&timing(), bits, 32, mode.dual());
            check_energy(job, mode, l, &bits, prices);
        }
    }
}

fn check_energy(
    job: &Workload<'_>,
    mode: PipelineMode,
    l: &LegReport,
    bits: &Bits,
    prices: &[(Prices, FrontPrices)],
) {
    let ev = &l.events;
    assert_eq!(l.energy.len(), 8);
    for (k, point) in l.energy.iter().enumerate() {
        let (p, fp) = &prices[k / ETAS.len()];
        let eta = ETAS[k % ETAS.len()];
        assert_eq!((point.clock_hz, point.eta), (p.hz, eta));
        assert_eq!(
            point.provenance,
            if p.hz == 10e6 {
                "CALIBRATED"
            } else {
                "[I] UNCALIBRATED"
            }
        );
        let expected =
            MeasuredLedger::of(ev, bits, (p, fp), eta, Gating::Clocked, mode.hold()).unwrap();
        assert_eq!(point.ledger, expected);
        assert_eq!(point.measured.core_j, expected.core());
        assert_eq!(point.restated.core_j, expected.base.core_restated());
        assert_ne!(point.measured.core_j, point.restated.core_j);
        let b = job.baseline_a_j.unwrap();
        for cost in [point.measured, point.restated] {
            let (x, y) = cost.core_j;
            let base = &expected.base;
            assert_eq!(
                cost.total_j,
                (
                    x + base.hold_mem.0 + base.memory.0 + base.rom_reads.0 + base.imem_reads.0,
                    y + base.hold_mem.1 + base.memory.1 + base.rom_reads.1 + base.imem_reads.1,
                )
            );
            assert_eq!(cost.ratio_vs_baseline_a, Some((x / b, y / b)));
            assert_eq!(cost.advantage_vs_baseline_a, Some((b / x, b / y)));
        }
        for end in &point.ends {
            let n = if mode.hold() == Hold::Stopped {
                5 - job.machines.len() as u64
            } else {
                0
            };
            let held_bits = (5 - n) * ev.cycles * 31 * 34;
            assert_eq!(point.restated_ring_j.0, held_bits as f64 * p.hold_at(eta).0);
            assert_eq!(end.parked.cycles, n * ev.cycles);
            assert_eq!(end.parked.stops, n);
            assert_eq!(
                end.restart_j,
                bits.context as f64 * n as f64 * p.restart.charge()
            );
            assert_eq!(
                end.stopped_j,
                bits.context as f64 * (n * ev.cycles) as f64 * p.restart.stopped
            );
            assert_eq!(end.tank.cycles, ev.cycles);
            assert_eq!(end.papr(), end.tank.peak_f / end.tank.mean_f);
            assert!(end.papr() > 1.0);
        }
    }
}
