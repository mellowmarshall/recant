//! Goal 5 of issue #524:
//! - Block step (`ramp/40`, `ramp/80`, `ramp/160`, `after_waves = 1`) at 1 MHz & 10 MHz (`Random`),
//!   plus 1 MHz `ramp/80` coupled decks (plain & trapped) for true `η` & `G`.
//! - 10 MHz 4-deck gate-drive block test `(a..d)` on `Seeded(1..=3)` & `Random` (`after_waves = 1`)
//!   + 10 MHz trapped coupled deck with trapezoid gate drives for true `η` & `G`.
//! - Mechanism of 1 MHz `STEADY_GATE_PARTS[1][2]` (`-0.0357 pt` T-gate PMOS term in `cell_steady roles[1]`)
//!   via transient SPICE waveform probe on deck `(c)` `(bank, bank)` vs `(d)` `(bank, trapezoid)`.

#[cfg(feature = "opt-in")]
use recant_spice::{
    asap7,
    bank_card_key::model_text,
    bank_cosim_jobs::{Block, Ctx, block_of},
    bank_gate_drives::STEADY_GATE_PARTS,
    bank_one_mhz as om,
    bank_phases::{self as ph, Drivers},
    bank_slow_cost as cost,
    bank_split::{role, split_of, step_timing},
    bank_step::{Step, kept_card},
    bank_trap_cap::CONTACT_OHM_FIN,
    bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv},
    bank_trap_g::GBase,
    bank_trap_rails as rl,
    cell_steady::{self, AFTER, deck_after, window},
    clocks::Timing,
    energy::integrate,
    lal2_sweep::CELL,
    s2lal_bench as sb,
    s2lal_cache::Cache,
    s2lal_load::Fanout,
    s2lal_tran::col,
};
use recant_spice::{
    bank::C_REF,
    bank_cosim::Pattern,
    clocks::{Shape, TICKS},
};

#[cfg(feature = "opt-in")]
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
#[cfg(feature = "opt-in")]
const MARGIN_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
#[cfg(feature = "opt-in")]
const TRAP: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
#[cfg(feature = "opt-in")]
const PATTERNS: [Pattern; 4] = [
    Pattern::Seeded(1),
    Pattern::Seeded(2),
    Pattern::Seeded(3),
    Pattern::Random,
];

#[cfg(feature = "opt-in")]
fn ctx(pick: usize, gates: Option<Timing>, after_waves: usize, steps: Option<f64>) -> Ctx {
    let mut c = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    kept_card(&model_text(c.bench.tools()).unwrap()).unwrap();
    c.gates = gates;
    c.after_waves = after_waves;
    c.steps_per_ramp = steps;
    c.threads = 1;
    c
}

#[cfg(feature = "opt-in")]
type EtasAt = (
    [[f64; 2]; 2],
    [[f64; 2]; 2],
    recant_spice::bank::Design,
    f64,
    (f64, f64),
);

#[cfg(feature = "opt-in")]
fn etas_at(pick: usize, gates: Option<Timing>, steps: Option<f64>) -> EtasAt {
    let plain = ctx(pick, gates, 0, steps);
    let vdd = plain.design.pick.vdd;
    let sw = tco::measure_corner_switch(
        plain.bench.tools(),
        &plain.bench.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        25.0,
        Some(TRAP.as_ref()),
    )
    .unwrap()
    .sw;
    let e =
        TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let blks = e
        .ctx
        .blocks_for(COSIM.as_ref(), &[Pattern::Random])
        .unwrap();
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let mut tc = ctx(pick, gates, 0, steps);
    tc.design = e.trapped.clone();
    let rt = ph::measure(&tc, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let drivers = [Drivers::Each, Drivers::Shared];
    let untrapped = drivers.map(|x| ph::of_rails(&e.ctx.design, &rp[0].cycles, x).eta);
    let trapped_eta = drivers.map(|x| ph::of_rails(&e.trapped, &rt[0].cycles, x).eta);
    let random = rl::block_energy(block_of(&blks, Pattern::Random));
    let ct_v2 = TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd;
    (untrapped, trapped_eta, e.trapped.clone(), ct_v2, random)
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal5_block_step_and_one_mhz_coupled() {
    for (pick, label) in [(1, "1 MHz SRAM 0.60 V"), (0, "10 MHz SRAM 0.70 V")] {
        let base = ctx(pick, None, 1, None);
        let (bank, trap) = (base.timing, base.timing.with_shape(Shape::Trapezoid));
        let mut d0 = 0.0;
        eprintln!("### {label} block step study, NOT yet converged (Random, after_waves=1):");
        for st in [40.0, 80.0, 160.0] {
            let cx = ctx(pick, None, 1, if st == 40.0 { None } else { Some(st) });
            let blks = cx
                .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
                .unwrap();
            assert!(blks[0].outcome.functional() && blks[1].outcome.functional());
            let (eb, et) = (rl::block_energy(&blks[0]), rl::block_energy(&blks[1]));
            if st == 40.0 {
                d0 = eb.0;
            }
            eprintln!(
                "  | ramp/{st:.0} | bank kept {:.4} pt (del {:.4} fJ) | trap kept {:.4} pt | bank-trap {:+.4} pt |",
                100.0 * eb.1 / d0,
                eb.0 * 1e15,
                100.0 * et.1 / d0,
                100.0 * (eb.1 - et.1) / d0,
            );
        }
    }

    // 1 MHz ramp/80 coupled decks (plain & trapped) for true η and G at ramp/80
    let (u40, t40, _, ct_v2, r40) = etas_at(1, None, None);
    let (u80, t80, _, _, r80) = etas_at(1, None, Some(80.0));
    let st80_blk = ctx(1, None, 1, Some(80.0))
        .blocks_at(
            COSIM.as_ref(),
            Pattern::Random,
            &[ctx(1, None, 1, None).timing],
        )
        .unwrap();
    let (ds80, ks80) = rl::block_energy(&st80_blk[0]);
    let st40_blk = ctx(1, None, 1, None)
        .blocks_at(
            COSIM.as_ref(),
            Pattern::Random,
            &[ctx(1, None, 1, None).timing],
        )
        .unwrap();
    let (ds40, ks40) = rl::block_energy(&st40_blk[0]);
    let g40 = GBase {
        base: [0, 1].map(|x| cost::loss_per_op(r40.1, r40.0, u40[x])),
        eta: t40,
        kept0: r40.1,
        del0: r40.0,
        ct_v2,
    };
    let g80 = GBase {
        base: [0, 1].map(|x| cost::loss_per_op(r80.1, r80.0, u80[x])),
        eta: t80,
        kept0: r80.1,
        del0: r80.0,
        ct_v2,
    };
    eprintln!(
        "### 1 MHz coupled step comparison (Random):
  ramp/40: u_eta={u40:.5?} t_eta={t40:.5?} G(code)={:.5?} G(steady)={:.5?}
  ramp/80: u_eta={u80:.5?} t_eta={t80:.5?} G(code)={:.5?} G(steady)={:.5?}",
        g40.g(r40.1, r40.0, 0.0),
        g40.g(ks40, ds40, 0.0),
        g80.g(r80.1, r80.0, 0.0),
        g80.g(ks80, ds80, 0.0),
    );
}

#[cfg(feature = "opt-in")]
fn four_steady(pick: usize, p: Pattern) -> [Block; 4] {
    let plain = ctx(pick, None, 1, None);
    let (bank, trap) = (plain.timing, plain.timing.with_shape(Shape::Trapezoid));
    let ad = plain.blocks_at(COSIM.as_ref(), p, &[bank, trap]).unwrap();
    let (b, c) = std::thread::scope(|s| {
        let hb = s.spawn(recant_meter::carry(move || {
            ctx(pick, Some(trap), 1, None).blocks_at(COSIM.as_ref(), p, &[bank])
        }));
        let hc = s.spawn(recant_meter::carry(move || {
            ctx(pick, Some(bank), 1, None).blocks_at(COSIM.as_ref(), p, &[trap])
        }));
        (hb.join().unwrap().unwrap(), hc.join().unwrap().unwrap())
    });
    [ad[0].clone(), b[0].clone(), c[0].clone(), ad[1].clone()]
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal5_ten_mhz_gate_drives_on_block() {
    let pick = 0;
    let plain = ctx(pick, None, 1, None);
    let trap = plain.timing.with_shape(Shape::Trapezoid);
    let mut rows = Vec::new();
    let mut rand_blocks = None;
    for p in PATTERNS {
        let bl = four_steady(pick, p);
        let (d0, _) = rl::block_energy(&bl[0]);
        let ks = [0, 1, 2, 3].map(|i| rl::block_energy(&bl[i]).1 / d0);
        let ok = [0, 1, 2, 3].map(|i| bl[i].outcome.functional());
        eprintln!(
            "  [10 MHz after_waves=1] {:?}: ok={ok:?} | (a) bank={:.4} (b) bank+trap_gates={:.4} (c) trap+bank_gates={:.4} (d) trap={:.4} | (b)-(a)={:+.4} (d)-(a)={:+.4}",
            p,
            100.0 * ks[0],
            100.0 * ks[1],
            100.0 * ks[2],
            100.0 * ks[3],
            100.0 * (ks[1] - ks[0]),
            100.0 * (ks[3] - ks[0]),
        );
        assert!(ok.iter().all(|&x| x));
        rows.push(ks);
        if p == Pattern::Random {
            rand_blocks = Some(bl);
        }
    }
    // 10 MHz trapped coupled deck with trapezoid gate drives
    let (u40, t40, trapped, ct_v2, r40) = etas_at(pick, None, None);
    let rb = rand_blocks.unwrap();
    let mut tb = ctx(pick, Some(trap), 0, None);
    tb.design = trapped.clone();
    let blks_base = ctx(pick, None, 0, None)
        .blocks_for(COSIM.as_ref(), &[Pattern::Random])
        .unwrap();
    let rt_trap = ph::measure(&tb, COSIM.as_ref(), &blks_base, &[Pattern::Random], 6).unwrap();
    let eta_trap =
        [Drivers::Each, Drivers::Shared].map(|x| ph::of_rails(&trapped, &rt_trap[0].cycles, x).eta);
    let g_a = GBase {
        base: [0, 1].map(|x| cost::loss_per_op(r40.1, r40.0, u40[x])),
        eta: t40,
        kept0: r40.1,
        del0: r40.0,
        ct_v2,
    };
    let g_b = GBase {
        eta: eta_trap,
        ..g_a
    };
    let (da, ka) = rl::block_energy(&rb[0]);
    let (db, kb) = rl::block_energy(&rb[1]);
    eprintln!(
        "  10 MHz Random steady block G: (a) {:?} eta={t40:.5?}, (b trap gates) {:?} eta={eta_trap:.5?}",
        g_a.g(ka, da, 0.0),
        g_b.g(kb, db, 0.0),
    );
    assert_eq!(rows.len(), 4);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal5_tgate_pmos_mechanism() {
    // 1 MHz SRAM 0.60 V buffer, tick/3200, AFTER = 1: deck (c) (bank, bank) vs (d) (bank, trap)
    let tools = asap7::tools_dir();
    let mut cache =
        recant_spice::s2lal_cache::Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv")))
            .unwrap();
    let b = recant_spice::vdd_flavor::bench(
        &tools,
        &mut cache,
        asap7::Flavor::Sram,
        recant_spice::vdd_flavor::Cond::TYPICAL,
    )
    .unwrap();
    let bank = Timing::new(0.60, 100e-9)
        .with_shape(Shape::Harmonic(recant_spice::harmonic::Bank::ideal(9)));
    let trap = Timing::new(0.60, 100e-9).with_shape(Shape::Trapezoid);
    let st = Step::trap(3200);
    let s = b.setup.with_fanout(Fanout::Buffer);
    let d_c = deck_after(&s, (CELL, true), (&bank, &bank), (st, AFTER));
    let d_d = deck_after(&s, (CELL, true), (&bank, &trap), (st, AFTER));
    let sb_trap =
        cell_steady::measure(&b, (CELL, false), MARGIN_STORE.as_ref(), (&trap, &trap), st).unwrap();
    let d_norm = sb_trap.delivered();

    let mut pmos_cache =
        Cache::open(Some(std::path::Path::new(MARGIN_STORE).join("bench.tsv"))).unwrap();
    let deck_hash = |s: &str| {
        s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
            (h ^ u64::from(x)).wrapping_mul(0x100_0000_01b3)
        })
    };
    let card = model_text(b.tools()).unwrap();
    let key = format!(
        "goal5 tgate pmos mechanism 1M 0.60V step{} after{AFTER} {:016x} {:016x} {:016x}",
        st.per_tick,
        deck_hash(&card),
        deck_hash(&d_c.text),
        deck_hash(&d_d.text)
    );
    let packed = pmos_cache
        .numbers(&key, || {
            let mut out_roles = [[0.0f64; TICKS]; 2];
            let mut out_gate = [[0.0f64; TICKS]; 2];
            let mut out_chan = [[0.0f64; TICKS]; 2];
            let mut totals = [0.0f64; 2];
            let mut stats_pmos = [(0.0f64, 0.0f64, 0.0f64); 2];
            for (idx, (_lbl, d, at)) in [
                ("(c) bank gates", &d_c, step_timing(&bank, &bank)),
                ("(d) trap gates", &d_d, step_timing(&bank, &trap)),
            ]
            .into_iter()
            .enumerate()
            {
                let (_o, tab) =
                    sb::run_deck_on(b.tools(), (&s, CELL, at), d, &[], (st.tmax(at), 1))?;
                let w = window(d, &bank);
                let oj = sb::outcome_over(&tab, (CELL, at), d, (w.0, w.0 + bank.cycle()))?;
                let sp = split_of(&tab, d.netlist.devices(), &bank, (w.0, 2), &oj)?;
                totals[idx] = sp.roles[1] / d_norm;
                let time = col(&tab, "time")?;
                let mut p_vgs_peak = 0.0f64;
                let mut p_vds_peak = 0.0f64;
                let mut p_id_sq = 0.0f64;
                let mut n_pmos = 0usize;
                for (k, nodes) in d.netlist.devices().iter().enumerate() {
                    if role(nodes) != 1 {
                        continue;
                    }
                    n_pmos += 1;
                    let (nd, ng, ns, _) = (&nodes[0], &nodes[1], &nodes[2], &nodes[3]);
                    let vd = col(&tab, &format!("v({nd})"))?;
                    let vg = col(&tab, &format!("v({ng})"))?;
                    let vs = col(&tab, &format!("v({ns})"))?;
                    let id = col(&tab, &format!("i(vm{k}d)"))?;
                    for j in 0..TICKS {
                        let (mut e_tick, mut e_g, mut e_c) = (0.0, 0.0, 0.0);
                        for c in 0..2 {
                            let a = w.0 + c as f64 * bank.cycle() + j as f64 * bank.tick();
                            for (x, n) in ["d", "g", "s", "b"].iter().zip(nodes) {
                                if n != "0" {
                                    let iv = col(&tab, &format!("i(vm{k}{x})"))?;
                                    let vv = col(&tab, &format!("v({n})"))?;
                                    let de = integrate(time, vv, iv, 1.0, a, a + bank.tick()).net();
                                    e_tick += de;
                                    if *x == "g" {
                                        e_g += de;
                                    } else if *x != "b" {
                                        e_c += de;
                                    }
                                }
                            }
                        }
                        out_roles[idx][j] += e_tick / 2.0;
                        out_gate[idx][j] += e_g / 2.0;
                        out_chan[idx][j] += e_c / 2.0;
                    }
                    let (i0, i1) = (
                        time.partition_point(|&x| x < w.0),
                        time.partition_point(|&x| x < w.1),
                    );
                    for t in i0..i1 {
                        p_vgs_peak = p_vgs_peak.max((vg[t] - vs[t]).abs());
                        p_vds_peak = p_vds_peak.max((vd[t] - vs[t]).abs());
                        p_id_sq += id[t] * id[t];
                    }
                }
                stats_pmos[idx] = (
                    p_vgs_peak,
                    p_vds_peak,
                    (p_id_sq / ((i1_count(time, w.0, w.1) * n_pmos) as f64)).sqrt(),
                );
            }
            let mut v = vec![totals[0], totals[1]];
            for s in stats_pmos {
                v.extend([s.0, s.1, s.2]);
            }
            for pair_v in [out_roles, out_gate, out_chan] {
                v.extend(
                    pair_v[0]
                        .iter()
                        .zip(&pair_v[1])
                        .map(|(a, b)| 100.0 * (a - b) / d_norm),
                );
            }
            Ok(v)
        })
        .unwrap();
    let totals = [packed[0], packed[1]];
    let stats_pmos = [
        (packed[2], packed[3], packed[4]),
        (packed[5], packed[6], packed[7]),
    ];
    for (idx, lbl) in ["(c) bank gates", "(d) trap gates"].into_iter().enumerate() {
        eprintln!(
            "  {lbl}: T-gate PMOS roles[1]={:.5} pt (total) | peak |Vgs|={:.4} V |Vds|={:.4} V rms|Id|={:.3e} A",
            100.0 * totals[idx],
            stats_pmos[idx].0,
            stats_pmos[idx].1,
            stats_pmos[idx].2
        );
    }
    let diff_ticks: Vec<f64> = packed[8..8 + TICKS].to_vec();
    let diff_sum: f64 = diff_ticks.iter().sum();
    let gate_ticks: Vec<f64> = packed[8 + TICKS..8 + 2 * TICKS].to_vec();
    let chan_ticks: Vec<f64> = packed[8 + 2 * TICKS..8 + 3 * TICKS].to_vec();
    eprintln!(
        "  T-gate PMOS (c) - (d) by tick (pt): {diff_ticks:+.4?} | sum={diff_sum:+.4} pt vs STEADY_GATE_PARTS[1][2]={:+.4} pt\n    gate sum={:+.4} pt {gate_ticks:+.4?} | chan sum={:+.4} pt {chan_ticks:+.4?}",
        STEADY_GATE_PARTS[1][2],
        gate_ticks.iter().sum::<f64>(),
        chan_ticks.iter().sum::<f64>()
    );
    let sc = cell_steady::measure_after(
        &b,
        (CELL, true),
        MARGIN_STORE.as_ref(),
        (&bank, &bank),
        (st, AFTER),
    )
    .unwrap();
    let sd = cell_steady::measure_after(
        &b,
        (CELL, true),
        MARGIN_STORE.as_ref(),
        (&bank, &trap),
        (st, AFTER),
    )
    .unwrap();
    assert!(sc.conserved(1e-6) && sd.conserved(1e-6));
    let role1 = |x: &cell_steady::Steady| x.split().unwrap().roles[1];
    assert!((100.0 * (role1(&sc) - role1(&sd)) / d_norm - diff_sum).abs() < 5e-4);
    assert!((diff_sum - STEADY_GATE_PARTS[1][2]).abs() < 5e-4);
}

#[cfg(feature = "opt-in")]
fn i1_count(time: &[f64], w0: f64, w1: f64) -> usize {
    time.partition_point(|&x| x < w1) - time.partition_point(|&x| x < w0)
}

#[test]
fn goal5_block_and_coupled_step_decks_are_periodic() {
    use recant_spice::bank_cosim::{Drive, Split};
    use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
    use recant_spice::bank_cosim_jobs::{block_body, block_chain};
    use recant_spice::bank_cosim_run::{BLOCK_WAVES, COSIM_WAVES, design};
    use recant_spice::bank_steady::not_periodic;
    use recant_spice::bank_trace::Stage;
    use recant_spice::coupled_steady::sines_periodic;
    use recant_spice::devices::{Device, Pair};
    use recant_spice::lal2_prefix as px;

    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let pair = Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    };
    let chain = block_chain(Pattern::Random, false, 1);
    let stage = Stage::of_data().unwrap();
    for (i, steps_opt) in [(1usize, Some(80.0)), (1, Some(160.0)), (0, Some(80.0))] {
        let bank = recant_spice::bank_cosim::timing(&px::PICKS[i]);
        let trap = bank.with_shape(Shape::Trapezoid);
        for (r, g) in [
            (&bank, None),
            (&bank, Some(&trap)),
            (&trap, Some(&bank)),
            (&trap, None),
        ] {
            let body = block_body((&chain, &pair, None), (r, g), steps_opt);
            let w = (
                BLOCK_WAVES as f64 * bank.cycle(),
                (BLOCK_WAVES + 1) as f64 * bank.cycle(),
            );
            let dt = g.unwrap_or(r).tick() / 40.0;
            let bad: Vec<String> = not_periodic(&body, w, dt, recant_spice::cell_steady::SLACK)
                .into_iter()
                .filter(|n| n.starts_with("Vph") || n.starts_with("Vcl"))
                .collect();
            assert!(
                bad.is_empty(),
                "pick {i} steps={steps_opt:?} non-periodic clocks: {bad:?}"
            );
        }
    }
    // Coupled deck with trap gates at 10 MHz
    let bank = recant_spice::bank_cosim::timing(&px::PICKS[0]);
    let trap = bank.with_shape(Shape::Trapezoid);
    let des = design(0, &stage);
    let cchain = px::chain(&Pattern::Random.waves(COSIM_WAVES));
    let blk = block_body((&cchain, &pair, None), (&bank, Some(&trap)), None);
    let n = des.bank.harmonics().count();
    let rails: Vec<Banked> = (0..TICKS)
        .map(|ph| Banked {
            ph,
            split: Split {
                c_block: 7e-15,
                replicas: 1000,
                rest: recant_spice::bank::Load {
                    c: C_REF - 7e-12,
                    tau: stage.tau,
                },
            },
            drive: Drive {
                j: vec![recant_spice::bank::Cx::new(1e-6, 2e-7); n],
                dc: 1e-7,
            },
            control: None,
            even: None,
        })
        .collect();
    let cd = coupled_deck(&blk, &des, &bank, &rails).unwrap();
    assert_eq!(sines_periodic(&cd, &bank, COSIM_WAVES), (true, TICKS * 5));
}
