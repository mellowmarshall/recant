#![doc = "Tier 1 store-key sensitivity and collision-resistance verification across audited builders (Part of #586)."]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::asap7::Flavor;
use crate::bank_card_key as bck;
use crate::bank_clampgen_bench as clampgen_bench;
use crate::bank_margin::{self as bm, Error, RAMPS};
use crate::bank_split as bsp;
use crate::bank_step::Step;
use crate::clocks::{Shape, Timing};
use crate::harmonic::Bank;
use crate::lal2::Family;
use crate::lal2_chain_jobs;
use crate::lal2_ring_run as ring_run;
use crate::s2lal::Cell;
use crate::s2lal_bench as sb;
use crate::s2lal_load::Fanout;
use crate::steady_key;
use crate::sweep_cache_key as sck;
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_chain::Chain;
use crate::vdd_flavor_runs::{self as vfr, Job};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> ScratchDir {
        let path = std::env::temp_dir().join(format!(
            "recant-spice-key-hygiene-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create key-hygiene scratch dir");
        ScratchDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_all_unique(label: &str, keys: &[String]) {
    let unique: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
    assert_eq!(
        unique.len(),
        keys.len(),
        "{label}: expected {} distinct keys, found {} (collision detected): {keys:?}",
        keys.len(),
        unique.len()
    );
}

#[test]
fn cartesian_flavor_card_osdi_step_vdd_suffix_tuples_never_collide() {
    let scratch = ScratchDir::new("matrix");
    let dir = scratch.path();
    let cards = [bck::sample_card(1.80), bck::sample_card(1.82)];
    let osdis: [&[u8]; 2] = [b"bsimcmg-osdi-alpha", b"bsimcmg-osdi-beta!"];
    let flavors = [Flavor::Sram, Flavor::Lvt, Flavor::Slvt, Flavor::Rvt];
    let vdds = [0.60, 0.70];
    let step_mults = [1.0, 0.5];
    let flat_mults = [sb::STORED_FLAT_FRACTION, 0.5];
    let wire_tags: [Option<&str>; 2] = [None, Some("w=p90")];

    let mut margin_keys = Vec::new();
    let mut split_keys = Vec::new();
    let mut clampgen_keys = Vec::new();
    let mut vf_keys = Vec::new();
    let mut steady_keys = Vec::new();
    let mut ring_keys = Vec::new();
    let mut sweep_keys = Vec::new();

    for (ci, card) in cards.iter().enumerate() {
        for (oi, osdi) in osdis.iter().enumerate() {
            let tl = bck::sample_tools(dir, &format!("c{ci}o{oi}"), card, osdi);
            let mtext = bck::model_text(&tl).expect("model_text");
            for (fi, &flavor) in flavors.iter().enumerate() {
                let shift = (0.0003 * (fi as f64 + 1.0), -0.006 * (fi as f64 + 1.0));
                let b = bck::sample_bench(
                    dir,
                    &format!("b{ci}{oi}{fi}"),
                    flavor,
                    ("TT", 25.0),
                    shift,
                    &tl,
                );
                let bsfx = bck::bench_suffix(&b);
                let bkey = steady_key::bench_key(&b);
                for &vdd in &vdds {
                    for &fmult in &flat_mults {
                        let base_t = Timing::new(vdd, RAMPS[1]);
                        let t = Timing {
                            flat: fmult * base_t.ramp,
                            ..base_t
                        };
                        let h = t.with_shape(Shape::Harmonic(Bank::ideal(9)));
                        for (si, &smult) in step_mults.iter().enumerate() {
                            let tmax = smult * sb::tmax(&h);
                            margin_keys.push(bm::card_key_at(flavor, &h, tmax, &bsfx, &mtext));
                            split_keys
                                .push(bsp::split_key(&b, flavor, &h, tmax).expect("split_key"));
                            let step = if si == 0 {
                                Step::trap(400)
                            } else {
                                Step::gear(800)
                            };
                            clampgen_keys.push(
                                clampgen_bench::real_c_key(&b, flavor, &h, (step, si))
                                    .expect("real_c_key"),
                            );
                            steady_keys.push(steady_key::key_after(
                                &bkey,
                                (Cell::Buffer, si == 0),
                                (&h, &h),
                                (step, si),
                                &mtext,
                            ));
                            for &wire in &wire_tags {
                                let job = Job {
                                    bench: &b,
                                    cell: Cell::Buffer,
                                    flavor,
                                    cond: Cond::TYPICAL,
                                    timing: h,
                                    wire: None,
                                };
                                let mut k = vfr::job_key_at(&job, tmax).expect("job_key_at");
                                if let Some(w) = wire {
                                    k = format!(
                                        "{}{}",
                                        vfr::key_with_step(
                                            Cell::Buffer,
                                            flavor,
                                            Cond::TYPICAL,
                                            &h,
                                            tmax,
                                            Some(w)
                                        ),
                                        bck::vf_suffix(&b, flavor, "TT", &mtext)
                                    );
                                }
                                vf_keys.push(k);
                            }
                        }
                        let rjob = (Cond::TYPICAL, t, 8, 4, false);
                        ring_keys.push(ring_run::job_key(&b, flavor, &rjob).expect("ring job_key"));
                        let deck = sb::deck(&b.setup, Cell::Buffer, &t, false, false);
                        sweep_keys.push(
                            sck::cell_deck_key(
                                &format!("s2 {} {} {:e}", flavor.lib(), vdd, fmult),
                                b.tools(),
                                &b.setup,
                                &t,
                                &deck,
                            )
                            .expect("cell_deck_key"),
                        );
                    }
                }
            }
        }
    }

    assert_all_unique("bank_margin::card_key_at", &margin_keys);
    assert_all_unique("bank_split::split_key", &split_keys);
    assert_all_unique("bank_clampgen_bench::real_c_key", &clampgen_keys);
    assert_all_unique("vdd_flavor_runs::job_key_at", &vf_keys);
    assert_all_unique("steady_key::key_after", &steady_keys);
    assert_all_unique("lal2_ring_run::job_key", &ring_keys);
    assert_all_unique("sweep_cache_key::cell_deck_key", &sweep_keys);

    let mut combined = Vec::new();
    for group in [
        &margin_keys,
        &split_keys,
        &clampgen_keys,
        &vf_keys,
        &steady_keys,
        &ring_keys,
        &sweep_keys,
    ] {
        combined.extend(group.iter().cloned());
    }
    assert_all_unique("cross-builder global namespace", &combined);
}

#[test]
fn audited_builders_preserve_portability_sensitivity_and_fail_closed_checks() {
    let scratch = ScratchDir::new("portable");
    let dir = scratch.path();
    let card_a = bck::sample_card(1.80);
    let card_b = bck::sample_card(1.83);
    let tl_a1 = bck::sample_tools(&dir.join("p1"), "a", &card_a, b"osdi-one");
    let tl_a2 = bck::sample_tools(&dir.join("p2"), "a", &card_a, b"osdi-one");
    let tl_card = bck::sample_tools(&dir.join("p3"), "c", &card_b, b"osdi-one");
    let tl_osdi = bck::sample_tools(&dir.join("p4"), "o", &card_a, b"osdi-two");

    let mk = |sub: &str, f: Flavor, corner: &str, temp: f64, sh: (f64, f64), tl: &_| {
        bck::sample_bench(&dir.join(sub), sub, f, (corner, temp), sh, tl)
    };
    let b1 = mk("b1", Flavor::Sram, "TT", 25.0, (0.0003, -0.0081), &tl_a1);
    let b2 = mk("b2", Flavor::Sram, "TT", 25.0, (0.0003, -0.0081), &tl_a2);
    let b_card = mk("bc", Flavor::Sram, "TT", 25.0, (0.0003, -0.0081), &tl_card);
    let b_osdi = mk("bo", Flavor::Sram, "TT", 25.0, (0.0003, -0.0081), &tl_osdi);
    let b_shift = mk("bs", Flavor::Sram, "TT", 25.0, (-0.012, -0.004), &tl_a1);
    let b_lvt = mk("bl", Flavor::Lvt, "TT", 25.0, (-0.0161, -0.0062), &tl_a1);
    let mut b_s2 = mk("bs2", Flavor::Sram, "TT", 25.0, (0.0003, -0.0081), &tl_a1);
    b_s2.setup.family = Family::S2lal;

    let t = Timing::new(0.60, RAMPS[1]);
    let h = t.with_shape(Shape::Harmonic(Bank::ideal(9)));
    let ch = Chain {
        depth: 2,
        fanout: 2,
    };

    assert_eq!(
        bm::bench_keys_on(&b1, (Flavor::Sram, 0.60), &[(RAMPS[1], Some(Error::None))]).unwrap(),
        bm::bench_keys_on(&b2, (Flavor::Sram, 0.60), &[(RAMPS[1], Some(Error::None))]).unwrap()
    );
    assert_eq!(
        bsp::mixed_key(&b1, Flavor::Sram, (&t, &h), sb::tmax(&h)).unwrap(),
        bsp::mixed_key(&b2, Flavor::Sram, (&t, &h), sb::tmax(&h)).unwrap()
    );
    assert_eq!(
        vf::vt_key(&b1, Flavor::Sram, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b2, Flavor::Sram, Cond::TYPICAL).unwrap()
    );
    assert_eq!(
        vf::tg_key(&b1, Flavor::Sram, Cond::TYPICAL, 0.60).unwrap(),
        vf::tg_key(&b2, Flavor::Sram, Cond::TYPICAL, 0.60).unwrap()
    );
    assert_eq!(
        vf::chain_key(&b1, Flavor::Sram, Cond::TYPICAL, ch, &t).unwrap(),
        vf::chain_key(&b2, Flavor::Sram, Cond::TYPICAL, ch, &t).unwrap()
    );

    let chain_keys = [
        lal2_chain_jobs::run_key("base", "body_a", &bck::model_text(&tl_a1).unwrap()),
        lal2_chain_jobs::run_key("base", "body_b", &bck::model_text(&tl_a1).unwrap()),
        lal2_chain_jobs::run_key("base", "body_a", &bck::model_text(&tl_card).unwrap()),
        lal2_chain_jobs::run_key("base", "body_a", &bck::model_text(&tl_osdi).unwrap()),
    ];
    assert_all_unique("lal2_chain_jobs::run_key", &chain_keys);

    let vt_variants = [
        vf::vt_key(&b1, Flavor::Sram, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b_card, Flavor::Sram, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b_osdi, Flavor::Sram, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b_lvt, Flavor::Lvt, Cond::TYPICAL).unwrap(),
    ];
    assert_all_unique("vdd_flavor::vt_key", &vt_variants);

    let tg_variants = [
        vf::tg_key(&b1, Flavor::Sram, Cond::TYPICAL, 0.60).unwrap(),
        vf::tg_key(&b_card, Flavor::Sram, Cond::TYPICAL, 0.60).unwrap(),
        vf::tg_key(&b_osdi, Flavor::Sram, Cond::TYPICAL, 0.60).unwrap(),
        vf::tg_key(&b1, Flavor::Sram, Cond::TYPICAL, 0.70).unwrap(),
    ];
    assert_all_unique("vdd_flavor::tg_key", &tg_variants);

    let sck_variants = [
        sck::cell_leak_key("lk", &b1, Cell::Buffer, 0.60).unwrap(),
        sck::cell_leak_key("lk", &b_card, Cell::Buffer, 0.60).unwrap(),
        sck::cell_leak_key("lk", &b_osdi, Cell::Buffer, 0.60).unwrap(),
        sck::cell_leak_key("lk", &b1, Cell::And, 0.60).unwrap(),
        sck::cell_leak_key("lk", &b1, Cell::Buffer, 0.70).unwrap(),
    ];
    assert_all_unique("sweep_cache_key::cell_leak_key", &sck_variants);

    let inv_variants = [
        sck::inverter_leak_key("il", b1.tools(), &b1.setup.pair, 25.0, 0.60).unwrap(),
        sck::inverter_leak_key("il", b_card.tools(), &b_card.setup.pair, 25.0, 0.60).unwrap(),
        sck::inverter_leak_key("il", b_osdi.tools(), &b_osdi.setup.pair, 25.0, 0.60).unwrap(),
        sck::inverter_leak_key("il", b1.tools(), &b1.setup.pair, 125.0, 0.60).unwrap(),
    ];
    assert_all_unique("sweep_cache_key::inverter_leak_key", &inv_variants);

    let cmos_variants = [
        sck::cmos_key("cm", &b1, 0.60, 1e-9, 2).unwrap(),
        sck::cmos_key("cm", &b_card, 0.60, 1e-9, 2).unwrap(),
        sck::cmos_key("cm", &b_osdi, 0.60, 1e-9, 2).unwrap(),
        sck::cmos_key("cm", &b1, 0.70, 1e-9, 2).unwrap(),
        sck::cmos_key("cm", &b1, 0.60, 1e-9, 4).unwrap(),
    ];
    assert_all_unique("sweep_cache_key::cmos_key", &cmos_variants);

    let rc_variants = [
        sck::rc_key("rc", b1.tools(), 0.60, (10e3, 1e-15), 1e-9).unwrap(),
        sck::rc_key("rc", b_osdi.tools(), 0.60, (10e3, 1e-15), 1e-9).unwrap(),
        sck::rc_key("rc", b1.tools(), 0.70, (10e3, 1e-15), 1e-9).unwrap(),
    ];
    assert_all_unique("sweep_cache_key::rc_key", &rc_variants);

    let j_ok = Job {
        bench: &b1,
        cell: Cell::Buffer,
        flavor: Flavor::Sram,
        cond: Cond::TYPICAL,
        timing: h,
        wire: None,
    };
    assert_eq!(
        j_ok.key().unwrap(),
        vfr::job_key_at(&j_ok, sb::tmax(&h)).unwrap()
    );
    assert_ne!(
        j_ok.key().unwrap(),
        Job {
            bench: &b_shift,
            ..j_ok
        }
        .key()
        .unwrap()
    );

    assert!(bck::check_lal2_bench(&b1, Flavor::Lvt).is_err());
    assert!(bck::check_lal2_bench(&b_s2, Flavor::Sram).is_err());
    assert!(clampgen_bench::real_c_key(&b1, Flavor::Lvt, &h, (Step::trap(400), 0)).is_err());
    assert!(bsp::split_key(&b_s2, Flavor::Sram, &h, sb::tmax(&h)).is_err());
    assert!(vfr::job_key_at(&j_ok, 0.0).is_err());
    assert!(vfr::job_key_at(&j_ok, f64::NAN).is_err());
    assert!(vfr::job_key_at(&j_ok, -1e-12).is_err());
    assert!(
        vfr::check_job(&Job {
            cond: Cond {
                corner: "TT",
                temp: f64::NAN
            },
            ..j_ok
        })
        .is_err()
    );
    assert!(
        bm::bench_keys_on_at(&b1, (Flavor::Sram, 0.60), &[(RAMPS[1], None)], |_| {
            f64::INFINITY
        })
        .is_err()
    );

    let mut missing = b1.clone_tools_missing(dir);
    assert!(bck::model_text(&missing).is_err());
    missing.models = b1.tools().models.clone();
    missing.osdi = dir.join("missing.osdi");
    assert!(bck::model_text(&missing).is_err());

    let kept_sram = [("sram", lal2_chain_jobs::fingerprint(&card_a))];
    assert_eq!(
        bck::at_with(card_a.clone(), Cond::TYPICAL, &kept_sram),
        None
    );
    assert!(
        bck::at_with(card_b.clone(), Cond::TYPICAL, &kept_sram).is_some()
            && bck::at_with(
                card_a.clone(),
                Cond {
                    corner: "SS",
                    temp: -40.0
                },
                &kept_sram
            )
            .is_some()
    );
    assert_ne!(
        bck::with_osdi((1, 100), card_a.clone(), &[("k", 1)]),
        bck::with_osdi((2, 100), card_a.clone(), &[("k", 1)])
    );
    assert_eq!(sb::flat_suffix(&t), "");
    assert_ne!(
        sb::flat_suffix(&Timing {
            flat: f64::NAN,
            ..t
        }),
        ""
    );
    assert_ne!(bck::bench_suffix(&b1), bck::bench_suffix(&b_shift));
    assert_ne!(
        bck::vf_bench_fingerprint(&b1.setup, b1.tg.shift),
        bck::vf_bench_fingerprint(&b_shift.setup, b_shift.tg.shift)
    );
    let mut b_own = mk("bown", Flavor::Sram, "TT", 25.0, (0.0003, -0.0081), &tl_a1);
    b_own.setup.fanout = Fanout::Own;
    assert_eq!(
        bck::bench_fingerprint(&b1.setup, b1.tg.shift),
        bck::bench_fingerprint(&b_own.setup, b_own.tg.shift)
    );
}

trait MissingToolsExt {
    fn clone_tools_missing(&self, dir: &Path) -> crate::deck::Tools;
}

impl MissingToolsExt for crate::s2lal_sweep::Bench {
    fn clone_tools_missing(&self, dir: &Path) -> crate::deck::Tools {
        let mut tl = self.tools().clone();
        tl.models = dir.join("no-such-card.lib");
        tl
    }
}

#[path = "key_hygiene_store.rs"]
mod store;
