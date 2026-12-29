#![doc = "Exercise the built CLI with the same JSON and numeric inputs as the library."]
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn run(args: &[&str], input: &Value, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-em3d"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_null() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    if success {
        serde_json::from_slice(&output.stdout).unwrap()
    } else {
        assert!(output.stdout.is_empty() && !output.stderr.is_empty());
        Value::Null
    }
}

#[test]
fn export_validate_and_reject_modified_document() {
    let mut doc = run(&["export"], &Value::Null, true);
    assert_eq!(run(&["validate", "-"], &doc, true)["entries"], 16);
    doc["entries"][4]["q_eff"] = json!(288.729);
    run(&["validate", "-"], &doc, false);
}

#[test]
fn evaluate_refined_optimization_and_check_margin() {
    let rows = run(&["optimize", "500000000"], &Value::Null, true);
    let results = rows.as_array().unwrap();
    assert_eq!(results.len(), 4);
    let pins = [
        (
            "air",
            [
                2.3026102527488868e-08,
                0.10319485719346307,
                2.8848389174538486e-13,
                569.110002108932,
            ],
        ),
        (
            "pcb",
            [
                1.5574886247928144e-08,
                0.21691959149128673,
                4.048136851880361e-13,
                166.36904039408373,
            ],
        ),
        (
            "package",
            [
                3.56021492596278e-08,
                0.7843018687475425,
                2.3521626678497394e-13,
                116.81644941439285,
            ],
        ),
        (
            "chip",
            [
                8.391122883014462e-09,
                0.7586009567035652,
                2.3827518568763054e-13,
                26.376331201789306,
            ],
        ),
    ];
    for (row, (name, reference)) in results.iter().zip(pins) {
        let best = &row["best"];
        assert_eq!(row["family"], name);
        assert_eq!(best["design"]["family"], name);
        assert_eq!(
            best,
            &run(&["evaluate", "-", "500000000"], &best["design"], true)
        );
        let val = |k: &str| best[k].as_f64().unwrap();
        for (key, expected) in ["l_h", "r_ac_cu_ohm", "c_p_f", "q_eff"]
            .into_iter()
            .zip(reference)
        {
            assert!(
                (val(key) / expected - 1.).abs() < 1e-8,
                "{name} {key}: {}",
                val(key)
            );
        }
        assert!(val("f_srf_hz") >= 1.5e9);
        assert!(val("r_ac_cu_ohm") > val("r_dc_ohm"));
        assert!(val("q_winding") > val("q_eff") && val("q_eff") > 0.);
        assert!(val("interturn_f") > 0. && val("shield_f") > 0.);
        assert!(
            (val("c_p_f") - val("interturn_f") - val("shield_f") - val("terminals_f")).abs()
                < 1e-25
        );
        assert!((val("delta_t_k") - val("theta_k_w") * val("loss_w")).abs() < 1e-10);
    }
    for f in ["499999", "500000001", "NaN", "inf"] {
        run(&["optimize", f], &Value::Null, false);
    }
}

#[test]
fn wound_sweep_and_thermal_probes() {
    let d = json!({
        "core": "AIR_SOLENOID",
        "material": "air",
        "turns": 34,
        "strands": 80,
        "strand_diam_mm": 0.0398,
        "standoff_mm": 0.,
        "air_gap_mm": 0.,
        "freq_hz": 1e6,
        "v_ac_rms_v": 0.67175,
        "ambient_c": 25.,
        "air_radius_mm": 11.,
        "air_length_mm": 18.,
        "bobbin_sections": 1,
        "worst_case_core_loss": false,
        "tan_delta_ins": 0.008
    });
    let coil = run(&["winding", "-"], &d, true);
    assert!((coil["q_eff"].as_f64().unwrap() - 242.21528963110308).abs() < 1e-7);
    let sweep = run(
        &["sweep", "500000", "1000000", "1250000"],
        &Value::Null,
        true,
    );
    for (i, (row, q)) in sweep
        .as_array()
        .unwrap()
        .iter()
        .zip([394.7188100523582, 339.47305207335853, 309.1800496032785])
        .enumerate()
    {
        assert_eq!(row["index"], [4, 2, 2][i]);
        assert!((row["q_eff"].as_f64().unwrap() - q).abs() < 1e-7);
    }
    let stack = run(
        &["thermal", "-", "6"],
        &json!({
            "tiers": 8,
            "si_thick_um": 16.64,
            "beol_bond_thick_um": 6.73,
            "tsv_area_frac": 0.0609,
            "h_sink_w_m2k": 22210.0,
            "p_circ_per_tier_w": 24.0,
            "q_tank_ref": 77.873
        }),
        true,
    );
    assert!((stack["max_dt_k"].as_f64().unwrap() - 20.796893962017172).abs() < 1e-8);
    let validation = run(&["thermal-validation"], &Value::Null, true);
    assert_eq!(validation["runaway_fail_closed_probe"]["runaway"], true);
    run(
        &["thermal", "-", "6"],
        &json!({
            "tiers": 0
        }),
        false,
    );
}
