//! Issue #1435 (Refs #586): 9-corner `0.70 V` / `0.60 V` switch leakage
//! `Re Z_act` decomposition (`CORNER_SAFE_BANK`) and 5 bounding-corner coupled
//! 8-phase `η` / `#142 G` verification (ideal even traps via `with_traps`;
//! switched-`C_L` bank not in the coupled loop).

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{LABELS, finish_audit, store_root_env};
#[cfg(feature = "opt-in")]
use recant_spice::{
    asap7::{self, Flavor},
    bank, bank_anchor as ba,
    bank_corner_g::{
        self as bcg, CornerCoupledG, MAX_RC26_OVER_RM, MAX_SERIES_R_OHM, PINNED_SWITCH_MEAS,
        PINNED_SWITCH_REZ, PINNED_SWITCH_WORST_CODE, SWITCH_CORNERS,
    },
    bank_cosim_jobs::{Block, Ctx},
    bank_phases::{self as ph, Drivers},
    bank_step::kept_card,
    bank_trap_cap::CapAct,
    bank_trap_corners::CORNER_SAFE_BANK,
    bank_trap_rails as rl, ngspice,
    ngspice_budget::{Ledger, recording},
    s2lal_cache::Cache,
    vdd_flavor::{self as vf, Cond},
};
use recant_spice::{
    bank::{C_REF, Cx, Design, Load},
    bank_card_key as bck,
    bank_corner_g::BOUNDING_CORNERS,
    bank_cosim::{self as bc, Drive, Pattern, Split},
    bank_cosim_coupled::{Banked, cosim_meta, coupled_deck},
    bank_cosim_jobs::{block_body, block_chain, cond_deck},
    bank_cosim_run::{BLOCK_WAVES, COSIM_WAVES, design},
    bank_even::with_traps,
    bank_one_mhz as om,
    bank_steady::not_periodic,
    bank_trace::Stage,
    bank_trap_cap as tc, bank_trap_corners as tco, cell_steady,
    clocks::TICKS,
    coupled_steady::sines_periodic,
    devices::{self, Device, Pair},
    lal2_prefix as px,
};
use std::collections::BTreeSet;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::path::PathBuf;
#[cfg(feature = "opt-in")]
use std::time::Instant;

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env("RECANT_CORNER_G_STORE")
}

#[cfg(feature = "opt-in")]
fn ctx_at(cosim: &Path, pick: usize, cond: Cond) -> Ctx {
    let mut c = Ctx::new_at(&asap7::tools_dir(), cosim, pick, cond).unwrap();
    if cond == Cond::TYPICAL {
        kept_card(&bck::model_text(c.bench.tools()).unwrap()).unwrap();
    }
    (c.after_waves, c.steps_per_ramp, c.threads) = (0, None, 1);
    c
}

#[cfg(feature = "opt-in")]
fn coupled_at_cond(
    cosim: &Path,
    pick: usize,
    cond: Cond,
    des: Design,
    blks: &[Block],
    ledger: &Ledger,
) -> Vec<ph::Eight> {
    let mut tc = ctx_at(cosim, pick, cond);
    tc.design = des;
    recording(ledger, || {
        ph::measure(&tc, cosim, blks, &[Pattern::Random], 6)
    })
    .unwrap()
}

fn sram_pair() -> Pair {
    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    }
}

fn mock_rails(des: &Design, stage: &Stage) -> Vec<Banked> {
    let n = des.bank.harmonics().count();
    (0..TICKS)
        .map(|ph| Banked {
            ph,
            split: Split {
                c_block: 7e-15,
                replicas: 1000,
                rest: Load {
                    c: C_REF - 7e-12,
                    tau: stage.tau,
                },
            },
            drive: Drive {
                j: vec![Cx::new(1e-6, 2e-7); n],
                dc: 1e-7,
            },
            control: None,
            even: None,
        })
        .collect()
}

#[test]
fn bank_corner_g_586_deck_periodicity_and_corner_cards() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("corner-g-586-unit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let pair = sram_pair();
    let chain = block_chain(Pattern::Random, false, 0);
    let cchain = px::chain(&Pattern::Random.waves(COSIM_WAVES));
    let stage = Stage::of_data().unwrap();
    let tools_for = |c: &str| {
        let card =
            format!("* stand-in 7nm_{c}_160803.pm\n.model nmos_sram nmos level=72 corner={c}\n");
        bck::sample_tools(&dir, c, &card, b"stand-in osdi")
    };

    for pick in 0..2 {
        let (base, vdd) = (bc::timing(&px::PICKS[pick]), px::PICKS[pick].vdd);
        let w = (
            BLOCK_WAVES as f64 * base.cycle(),
            (BLOCK_WAVES + 1) as f64 * base.cycle(),
        );
        let body = block_body((&chain, &pair, None), (&base, None), None);
        let bad = not_periodic(&body, w, base.tick() / 40.0, cell_steady::SLACK)
            .into_iter()
            .any(|n| n.starts_with("Vph") || n.starts_with("Vcl"));
        assert!(!bad, "pick {pick} block deck non-periodic Vph/Vcl");

        let plain_des = design(pick, &stage);
        let trap_des = with_traps(&plain_des, om::CM);
        let cblk = block_body((&cchain, &pair, None), (&base, None), None);
        let cd_plain =
            coupled_deck(&cblk, &plain_des, &base, &mock_rails(&plain_des, &stage)).unwrap();
        let cd_trap =
            coupled_deck(&cblk, &trap_des, &base, &mock_rails(&trap_des, &stage)).unwrap();
        assert_eq!(
            sines_periodic(&cd_plain, &base, COSIM_WAVES),
            (true, TICKS * 5)
        );
        assert_eq!(
            sines_periodic(&cd_trap, &base, COSIM_WAVES),
            (true, TICKS * 5)
        );

        let (mut sw_specs, mut blk_keys, mut cpl_keys) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for cond in BOUNDING_CORNERS {
            let tl = tools_for(cond.corner);
            let (tag, tline) = (
                format!("corner={}", cond.corner),
                format!(".temp {}\n", cond.temp),
            );
            let inc = format!(".include {}", tl.models.display());
            let sw_deck =
                tco::corner_switch_deck(&tl, &pair.nmos, tc::CONTACT_OHM_FIN, vdd, cond.temp);
            assert!(sw_deck.contains(&tline) && sw_deck.contains(&inc));
            let spec = tco::portable_spec(&tl, &sw_deck).unwrap();
            assert!(spec.contains(&tag) && spec.contains(&tline) && sw_specs.insert(spec));

            let hdr = devices::header(&tl, "corner block", cond.temp, vdd);
            assert!(hdr.contains(&tline) && hdr.contains(&inc));
            let kd = cond_deck(&tl, cond, &body).unwrap();
            assert!(kd.contains(&format!("* temp {}\n", cond.temp)) && kd.contains(&tag));
            assert!(blk_keys.insert(kd));

            let kp = cosim_meta(
                (&tl, cond, None),
                (&cd_plain, "", ""),
                ("plain", TICKS, COSIM_WAVES + 1, 0),
            )
            .unwrap()
            .0;
            let kt = cosim_meta(
                (&tl, cond, None),
                (&cd_trap, "", ""),
                ("trap", TICKS, COSIM_WAVES + 1, 3),
            )
            .unwrap()
            .0;
            assert!(kp != kt && cpl_keys.insert(kp) && cpl_keys.insert(kt));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1435 9-corner 0.70V/0.60V switch Re Z decomposition)"]
fn corner_switch_rez_decomposition() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    std::fs::create_dir_all(&cosim).unwrap();
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv"))).unwrap();
    let stage = Stage::of_data().unwrap();
    let designs = [0, 1].map(|p| with_traps(&design(p, &stage), om::CM));
    let vdds = [px::PICKS[0].vdd, px::PICKS[1].vdd];
    let mut rows: [Vec<bcg::CornerSwitchRow>; 2] = [Vec::new(), Vec::new()];

    for (ci, &cond) in SWITCH_CORNERS.iter().enumerate() {
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond).unwrap();
        let (bt, nmos) = (b.tools(), &b.setup.pair.nmos);
        if cond == Cond::TYPICAL {
            kept_card(&bck::model_text(bt).unwrap()).unwrap();
        }
        for pick in 0..2 {
            let cs = tco::measure_corner_switch(
                bt,
                nmos,
                tc::CONTACT_OHM_FIN,
                vdds[pick],
                cond.temp,
                Some(&trap),
            )
            .unwrap();
            let pin_cs = bcg::corner_switch_of(PINNED_SWITCH_MEAS[pick][ci]);
            let meas = [
                cs.sw.r_on_fin,
                cs.sw.c_on_fin,
                cs.sw.c_off_fin,
                cs.sw.g_off_fin,
                cs.i_off_vdd_fin,
            ];
            let pmeas = [
                pin_cs.sw.r_on_fin,
                pin_cs.sw.c_on_fin,
                pin_cs.sw.c_off_fin,
                pin_cs.sw.g_off_fin,
                pin_cs.i_off_vdd_fin,
            ];
            for (a, b) in meas.into_iter().zip(pmeas) {
                assert!(
                    (a / b - 1.0).abs() < 1e-5,
                    "pick {pick} {cond:?}: {a:e} vs {b:e}"
                );
            }
            let row = bcg::eval_corner_switch(cond, &CORNER_SAFE_BANK, cs, &designs[pick]);
            let exact = tc::act_series_r(
                CapAct::new(&CORNER_SAFE_BANK, &cs.sw, row.worst_code),
                designs[pick].w(row.worst_k),
            );
            assert!((row.worst.total_ohm - exact).abs() <= 1e-12 * exact.max(1.0));
            assert!((row.worst.on_ohm + row.worst.off_ohm - exact).abs() <= 1e-12 * exact.max(1.0));
            assert_eq!(
                (row.worst_code, row.worst_k),
                (PINNED_SWITCH_WORST_CODE[pick][ci], 2)
            );
            for (a, b) in row.rez_row().into_iter().zip(PINNED_SWITCH_REZ[pick][ci]) {
                assert!((a - b).abs() < 1e-5, "pick {pick} {cond:?}: {a} vs {b}");
            }
            assert_eq!(
                row.pass_2ohm,
                pick == 0 || (cond.corner != "SS" && cond.temp <= 25.0)
            );
            if pick == 1 {
                assert!(row.pass_rc26_rm);
            }
            rows[pick].push(row);
        }
    }

    for (pick, rvec) in rows.iter().enumerate() {
        eprintln!(
            "=== {} #1435 9-corner CORNER_SAFE_BANK Re Z_act split (max<={MAX_SERIES_R_OHM} ohm, r_c26/R_m<{MAX_RC26_OVER_RM}) ===",
            LABELS[pick]
        );
        for r in rvec {
            let s = &r.cs.sw;
            eprintln!(
                "  | {} {:>5.1}C | R_on={:.6} C_on={:.6e} C_off={:.6e} G_off={:.6e} I_off={:.6e} | worst={:?}@k{} tot={:.6} on={:.6} off={:.6} (bp={:.6} arr={:.6} cross={:+.6e}) | c26={:.6} (on={:.6} off={:.6}) c26/Rm={:.6} | <=2:{} <0.06:{} |",
                r.cond.corner,
                r.cond.temp,
                s.r_on_fin,
                s.c_on_fin,
                s.c_off_fin,
                s.g_off_fin,
                r.cs.i_off_vdd_fin,
                r.worst_code,
                r.worst_k,
                r.worst.total_ohm,
                r.worst.on_ohm,
                r.worst.off_ohm,
                r.worst.off_bypass_ohm,
                r.worst.off_array_ohm,
                r.worst.loading_cross_ohm,
                r.c26.total_ohm,
                r.c26.on_ohm,
                r.c26.off_ohm,
                r.r_c26_over_rm,
                r.pass_2ohm,
                r.pass_rc26_rm,
            );
        }
    }

    eprintln!("=== 0.60 V 125 C diagnostic fin-upsizing vs C_base scaling (CORNER_SAFE_BANK) ===");
    for r in rows[1].iter().filter(|r| r.cond.temp == 125.0) {
        let sw = &r.cs.sw;
        for fscale in [1u32, 2, 4] {
            let p = bcg::probe_scaling(&CORNER_SAFE_BANK, sw, &designs[1], fscale, 1.0);
            eprintln!(
                "  fin {}x [{} 125C]: worst={:?}@k{} tot={:.6} on={:.6} off={:.6} | bp_k2={:.6} (on={:.6}) | c0_k2={:.6} (off={:.6})",
                fscale,
                r.cond.corner,
                p.worst_code,
                p.worst_k,
                p.worst.total_ohm,
                p.worst.on_ohm,
                p.worst.off_ohm,
                p.bypass_k2.total_ohm,
                p.bypass_k2.on_ohm,
                p.code0_k2.total_ohm,
                p.code0_k2.off_ohm,
            );
        }
        let c1 = bcg::probe_scaling(&CORNER_SAFE_BANK, sw, &designs[1], 1, 1.0);
        for cscale in [1.0f64, 2.0, 4.0, 5.0] {
            let p = bcg::probe_scaling(&CORNER_SAFE_BANK, sw, &designs[1], 1, cscale);
            eprintln!(
                "  cbase {:.0}x ({:.0}pF) [{} 125C]: worst={:?}@k{} tot={:.6} on={:.6} off={:.6} | c0_k2={:.6} ratio={:.4}x (vs {:.0}x)",
                cscale,
                CORNER_SAFE_BANK.c_base * cscale * 1e12,
                r.cond.corner,
                p.worst_code,
                p.worst_k,
                p.worst.total_ohm,
                p.worst.on_ohm,
                p.worst.off_ohm,
                p.code0_k2.total_ohm,
                c1.code0_k2.off_ohm / p.code0_k2.off_ohm,
                cscale * cscale,
            );
        }
    }

    finish_audit("corner_switch_rez_decomposition", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1435 bounding-corner coupled eta and G)"]
fn bounding_corner_coupled_g() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let cosim = root.join("bank-cosim");
    std::fs::create_dir_all(&cosim).unwrap();
    let t0 = Instant::now();

    let mut results: [Vec<CornerCoupledG>; 2] = [Vec::new(), Vec::new()];
    for (ci, &cond) in BOUNDING_CORNERS.iter().enumerate() {
        let tc0 = Instant::now();
        let prepped = std::thread::scope(|sc| {
            let prep = |pick: usize| {
                let (c, l) = (&cosim, ledger.clone());
                move || {
                    let plain = ctx_at(c, pick, cond);
                    let trapped = with_traps(&plain.design, om::CM);
                    let blks = recording(&l, || plain.blocks_for(c, &[Pattern::Random])).unwrap();
                    let (del0, kept0) = rl::block_energy(&blks[0]);
                    let vdd = plain.design.pick.vdd;
                    let ct_v2 = TICKS as f64 * (trapped.c0() + bank::C_REF) * vdd * vdd;
                    (plain.design, trapped, del0, kept0, ct_v2, blks)
                }
            };
            let h0 = sc.spawn(recant_meter::carry(prep(0)));
            let h1 = sc.spawn(recant_meter::carry(prep(1)));
            [h0.join().unwrap(), h1.join().unwrap()]
        });

        for (pick, p) in prepped.iter().enumerate() {
            let (plain_des, trapped_des, del0, kept0, ct_v2, blks) = p;
            let (rp, rt) = std::thread::scope(|sc| {
                let (c, l0, l1) = (&cosim, ledger.clone(), ledger.clone());
                let (d0, d1) = (plain_des.clone(), trapped_des.clone());
                let h0 = sc.spawn(recant_meter::carry(move || {
                    coupled_at_cond(c, pick, cond, d0, blks, &l0)
                }));
                let h1 = sc.spawn(recant_meter::carry(move || {
                    coupled_at_cond(c, pick, cond, d1, blks, &l1)
                }));
                (h0.join().unwrap(), h1.join().unwrap())
            });
            let drs = [Drivers::Each, Drivers::Shared];
            let u_eta = drs.map(|x| ph::of_rails(plain_des, &rp[0].cycles, x).eta);
            let t_eta = drs.map(|x| ph::of_rails(trapped_des, &rt[0].cycles, x).eta);
            let row = CornerCoupledG {
                cond,
                functional: [
                    blks[0].outcome.functional(),
                    rp[0].outcome.functional(),
                    rt[0].outcome.functional(),
                ],
                used: [
                    blks[0].outcome.used(),
                    rp[0].outcome.used(),
                    rt[0].outcome.used(),
                ],
                del0_j: *del0,
                kept0_pt: 100.0 * kept0 / del0,
                ct_v2_j: *ct_v2,
                u_eta,
                t_eta,
                g: ba::coupled_g(u_eta, t_eta, *del0, *kept0, *ct_v2),
            };
            let pin = bcg::pinned_coupled(pick, ci);
            assert_eq!(row.functional, pin.functional);
            for (a, b) in row.used.into_iter().zip(pin.used) {
                assert!(
                    (a - b).abs() < 1e-4,
                    "pick {pick} {cond:?} used: {a} vs {b}"
                );
            }
            assert!((row.del0_j / pin.del0_j - 1.0).abs() < 1e-5);
            assert!((row.kept0_pt - pin.kept0_pt).abs() < 1e-5);
            assert!((row.ct_v2_j / pin.ct_v2_j - 1.0).abs() < 1e-7);
            for d in 0..2 {
                for s in 0..2 {
                    assert!((row.u_eta[d][s] - pin.u_eta[d][s]).abs() < 1e-5);
                    assert!((row.t_eta[d][s] - pin.t_eta[d][s]).abs() < 1e-5);
                    assert!((row.g[d][s] - pin.g[d][s]).abs() < 1e-5);
                }
            }
            eprintln!(
                "  DONE [{:.1}s corner {:.1}s total] {} | {} {:>5.1}C | func={:?} used={:.4?} | del0={:.8e} J kept0={:.6} pt ct_v2={:.8e} | u_eta={:.8?} | t_eta={:.8?} | G={:.6?}",
                tc0.elapsed().as_secs_f64(),
                t0.elapsed().as_secs_f64(),
                LABELS[pick],
                cond.corner,
                cond.temp,
                row.functional,
                row.used,
                row.del0_j,
                row.kept0_pt,
                row.ct_v2_j,
                row.u_eta,
                row.t_eta,
                row.g,
            );
            results[pick].push(row);
        }
    }

    for (pick, rvec) in results.iter().enumerate() {
        eprintln!(
            "=== {} #1435 bounding-corner coupled G summary (ideal even traps, ramp/40) ===",
            LABELS[pick]
        );
        for r in rvec {
            eprintln!(
                "  | {} {:>5.1}C | func={:?} used={:.4?} | del0={:.6} fJ | kept={:.6} pt | u_eta={:.8?} | t_eta={:.8?} | G={:.6?} |",
                r.cond.corner,
                r.cond.temp,
                r.functional,
                r.used,
                r.del0_j * 1e15,
                r.kept0_pt,
                r.u_eta,
                r.t_eta,
                r.g,
            );
        }
    }

    finish_audit("bounding_corner_coupled_g", &ledger, audit0);
}
