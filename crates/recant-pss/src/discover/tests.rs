use super::*;
use crate::{circuit, external, waveform::CLAMP};
use serde_json::json;
use std::{fs, path::Path};
use tempfile::tempdir;

fn job(workspace: &Path) -> Discovery {
    Discovery {
        workspace: workspace.to_owned(),
        lab: None,
        circuit: "xor".into(),
        deck: None,
        budget: 2,
        top: 1,
        steps: 192,
        intervals: 48,
    }
}

#[test]
fn harmonic_extrema_reach_both_rails_including_split_peaks() {
    let mut cell = circuit::xor(0., false);
    for ratio in [-0.25, 0., 1. / 9., 0.125, 0.25] {
        cell.shape(-0.15, ratio, false).unwrap();
        let (dc, a1, a3) = cell.amplitudes();
        assert!((dc - 0.825).abs() < 1e-15);
        assert!((a3 / a1 - ratio).abs() < 1e-15);
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for i in 0..16384 {
            let v = cell.clock(0, f64::from(i) / 16384.);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        assert!((lo - cell.low).abs() < 1e-7 && (hi - cell.vdd).abs() < 1e-7);
    }
}

#[test]
fn sizing_and_shifting_keep_launch_devices_and_restore_ground() {
    let original = circuit::xor(0., true);
    let design = Design {
        pass: 400,
        keeper: 350,
        length: 600,
        shifted: true,
        trough: -150,
        third: -80,
    };
    let mut cell = design.circuit(&original).unwrap();
    assert_eq!(cell.ids["vclamp"], CLAMP);
    assert!(!cell.ids.contains_key("y0"));
    assert_eq!(cell.initial[CLAMP], -0.15);
    assert!(cell.mos.iter().any(|m| m.weak));
    for (before, after) in original.mos.iter().zip(&cell.mos) {
        let model = &cell.models[after.model];
        if before.nodes[0] == 2 || before.body == 1 {
            assert_eq!(model, &original.models[before.model]);
            assert_eq!(after.nodes, before.nodes);
        } else if before.nodes[2] == 0 {
            assert_eq!((after.nodes[2], after.body), (CLAMP, CLAMP));
            assert!(model.contains(if before.weak {
                "w=0.28u l=0.6u"
            } else {
                "w=0.35u l=0.28u"
            }));
        } else {
            assert!(model.contains("w=0.4u l=0.28u ad=0.192p"));
        }
    }
    cell.shape(-0.02, 0., true).unwrap();
    cell.shape(0., 0., false).unwrap();
    assert_eq!(cell.ids, original.ids);
    assert_eq!(cell.names, original.names);
    assert_eq!(cell.initial, original.initial);
    for (before, after) in original.mos.iter().zip(&cell.mos) {
        assert_eq!((before.nodes, before.body), (after.nodes, after.body));
    }
}

#[test]
fn rank_preserves_worst_and_hot_tradeoffs_in_xor_sweep() {
    let trial = |pass, trough, third, energies| Trial {
        design: Design {
            pass,
            keeper: 350,
            trough,
            third,
            ..BASE
        },
        energies,
        rank: 0,
    };
    let mut rows = [
        trial(
            400,
            -60,
            0,
            [
                2.836181097435513e-15,
                1.745306785395165e-14,
                5.347773370446217e-14,
            ],
        ),
        trial(
            400,
            -100,
            250,
            [
                8.138351045023175e-15,
                5.2907373652118435e-14,
                5.090652591770091e-14,
            ],
        ),
        trial(
            500,
            -20,
            80,
            [
                2.7856438601261997e-15,
                1.9901395063760844e-14,
                5.106598414239e-14,
            ],
        ),
        trial(
            500,
            -40,
            50,
            [
                2.6492995458079734e-15,
                1.9059366739571163e-14,
                5.0730524017831603e-14,
            ],
        ),
    ];
    search::rank(&mut rows);
    assert_eq!(
        rows.each_ref().map(|t| (t.design.third, t.rank)),
        [(50, 1), (80, 2), (250, 2), (0, 3)]
    );
}

#[test]
fn external_cell_requires_driven_rails_and_legal_ports() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("cell.cir");
    let deck = "* pss 1.8 250000 3
M0_0 x0b0c0z0h x0b0c0z1h s0 vdd restore
M0_1 x0b0c0z0h x0b0c0z1h 0 0 keeper
M0_7 x0b0c0z1h x0b0c0z0h s0 vdd restore
M0_8 x0b0c0z1h x0b0c0z0h 0 0 keeper
C0_0 x0b0c0z0h 0 35f
* bit x0b0c0z0h x0b0c0z1h 0 110
.end";
    fs::write(&path, deck).unwrap();
    let cell = external::read(&path).unwrap();
    assert_eq!((cell.vdd, cell.hz, cell.orbit), (1.8, 250000., 3));
    assert_eq!(cell.bits[0].values, [1, 1, 0]);
    assert_eq!((cell.mos.len(), cell.caps.len()), (4, 1));
    for (from, to) in [
        ("s0", "p0"),
        ("110", "10"),
        ("M0_7", "M0_0"),
        ("35f", "NaNf"),
        ("x0b0c0z1h 0 110", "open 0 110"),
        ("250000", "inf"),
    ] {
        fs::write(&path, deck.replace(from, to)).unwrap();
        assert!(external::read(&path).is_err(), "{from} -> {to}");
    }
}

#[test]
fn physical_exclusion_applies_without_private_cards_or_database() {
    let tmp = tempdir().unwrap();
    let run = prepare(&job(tmp.path())).unwrap();
    let (pool, blocked) = search::screen(None, &run, false).unwrap();
    assert_eq!(blocked, 4 * 3 * 3 * 13);
    assert!(pool.contains(&BASE));
    assert!(pool.iter().all(|d| d.trough > -150 || d.shifted));
    assert!(pool.iter().any(|d| d.trough == -250 && d.shifted));
    assert!(!tmp.path().join("lab.db").exists());
    recant_lab::init(tmp.path()).unwrap();
    assert_eq!(search::screen(None, &run, false).unwrap(), (pool, blocked));
}

#[test]
fn explicit_lab_fails_closed_and_matches_physical_corner_before_simulation() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("lab");
    let mut discovery = job(tmp.path());
    discovery.lab = Some(root.join("lab.db"));
    let check = || {
        crate::simulate(
            [
                "discover",
                tmp.path().to_str().unwrap(),
                "xor",
                "--lab-root",
                root.to_str().unwrap(),
            ]
            .map(String::from)
            .into_iter(),
        )
        .unwrap_err()
    };
    assert!(check().contains("lab screening failed"));
    assert!(!root.exists());
    let card = json!({
        "card_id":"D","domain":"simulation","kind":"DEAD","title":"Supply limit",
        "summary":"Recheck the cold corner","reopen_condition":"Measure a new supply",
        "measured":{"match_rules":[{"all":[
            {"field":"circuit","eq":"xor"},{"field":"vdd_v","eq":1.8},
            {"field":"f_clk_hz","eq":250000},{"field":"corner","eq":"SS"},
            {"field":"temp_c","eq":-40},{"field":"trough_mv","eq":0}
        ]}]}
    });
    recant_lab::log_card(&root, card, None).unwrap();
    assert!(check().contains("blocked baseline"));
    assert!(
        discover(&discovery)
            .unwrap_err()
            .contains("blocked baseline")
    );
    fs::write(root.join("lab.db"), "corrupt").unwrap();
    assert!(check().contains("lab screening failed"));
}

#[test]
fn failed_hot_run_blocks_only_the_matching_design() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let run = prepare(&job(root)).unwrap();
    let params = json!({"pass_nm":500,"keeper_nm":280,"clamp_length_nm":1000,
        "trough_mv":-20,"shifted":true,"clamp_mv":-20,"a3_a1":0,
        "circuit":"xor","vdd_v":1.8,"f_clk_hz":250000,"pdk":"gf180",
        "corner":"FF","temp_c":125});
    recant_lab::log_run(
        root,
        json!({"run_id":"hot","domain":"simulation","verdict":"FAIL","params":params}),
        &[],
        None,
    )
    .unwrap();
    let (pool, blocked) = search::screen(None, &run, false).unwrap();
    assert_eq!(blocked, 4 * 3 * 3 * 13 + 1);
    assert!(!pool.contains(&Design {
        trough: -20,
        shifted: true,
        ..BASE
    }));
    assert!(pool.contains(&Design {
        trough: -20,
        ..BASE
    }));
}
