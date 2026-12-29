#![doc = "Offline regression against the frozen Interface B catalog."]
use recant_em3d::{export, validate};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{f64::consts::TAU, process::Command};

fn frozen() -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_recant-em3d"))
        .arg("export")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn canonical(v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_f64() => format!("{:.7e}", n.as_f64().unwrap()),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        Value::Object(m) => {
            let mut keys: Vec<_> = m.keys().collect();
            keys.sort_unstable();
            let pairs = keys
                .iter()
                .map(|k| format!("{k}={}", canonical(&m[*k])))
                .collect::<Vec<_>>();
            format!("{{{}}}", pairs.join(","))
        }
        _ => v.to_string(),
    }
}

#[test]
fn frozen_all_fields_to_eight_significant_digits() {
    let data = &frozen();
    assert_eq!(data["schema_version"], "recant.em3d_resonator.v1");
    assert_eq!(data["entries"].as_array().unwrap().len(), 16);
    let digest = Sha256::digest(canonical(data).as_bytes());
    assert_eq!(
        format!("{digest:x}"),
        "615715350c865f24e3f2766f4bd7b3458bd15a55c9e05297263b994d31b453bd"
    );
    assert_eq!(*data, export().unwrap());
    validate(data).unwrap();
}

#[test]
fn port_admittance_counts_capacitance_once() {
    let mut count = 0;
    for e in frozen()["entries"].as_array().unwrap() {
        let val = |k: &str| e[k].as_f64().unwrap();
        let omega = TAU * val("f_hz");
        let x = omega * val("l_h");
        let r = val("r_ac_ohm");
        assert!((x / r / val("q_winding") - 1.).abs() < 1e-12);
        assert_eq!(
            e["q_eff_basis"],
            if e["domain"] == "thermal_stack" {
                "port_with_cp_at_25c"
            } else {
                "port_with_cp"
            }
        );
        if e["domain"] != "wound_coil_1mhz" {
            continue;
        }
        count += 1;
        let real = r / (r * r + x * x);
        let imag = omega * val("c_p_f") - x / (r * r + x * x);
        let port = -imag / real;
        assert!((port / val("q_eff") - 1.).abs() <= 1e-6);
        assert!(val("q_eff") < val("q_winding"));
        if e["id"].as_str().unwrap().ends_with("750uh") {
            assert!((val("q_eff") - 265.63213628282216).abs() < 1e-7);
            assert!((val("q_winding") - 288.7290529723849).abs() < 1e-7);
        }
    }
    assert_eq!(count, 6);
}

#[test]
fn one_percent_q_errors_are_rejected_in_every_domain() {
    let valid = frozen();
    for i in 0..16 {
        for k in ["q_eff", "q_winding"] {
            for scale in [0.99, 1.01] {
                let mut bad = valid.clone();
                bad["entries"][i][k] = json!(scale * valid["entries"][i][k].as_f64().unwrap());
                assert!(validate(&bad).is_err(), "{i} {k} {scale}");
            }
        }
    }
}

#[test]
fn reject_missing_extra_and_inconsistent_fields() {
    let valid = frozen();
    for (k, v) in [
        ("f_srf_hz", json!(1e6)),
        ("f_srf_hz", json!(9e5)),
        ("q_eff_basis", json!("port_with_cp_at_25c")),
        ("verified_by_exact_pde", json!(false)),
        ("mesh_err_pct", json!(2.)),
        ("solver_err_pct", json!(3.)),
        ("l_h", json!(-1.)),
        ("c_p_f", Value::Null),
        ("extra", json!(true)),
    ] {
        let mut data = valid.clone();
        data["entries"][0][k] = v;
        assert!(validate(&data).is_err(), "{k}");
    }
    let mut data = valid.clone();
    data["entries"][0]["design"]["turns"] = json!(1);
    assert!(validate(&data).is_err());
    let mut data = valid.clone();
    data["entries"][6]
        .as_object_mut()
        .unwrap()
        .remove("r_eff_ohm");
    assert!(validate(&data).is_err());
    let mut data = valid.clone();
    data["entries"][1] = data["entries"][0].clone();
    assert!(validate(&data).is_err());
    let mut data = valid.clone();
    data["entries"].as_array_mut().unwrap().pop();
    assert!(validate(&data).is_err());
}
