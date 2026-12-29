use super::*;
use crate::coils::load;
use std::f64::consts::TAU;

fn entry() -> Value {
    let coil = Coil {
        l_h: 193e-6,
        rac_ohm: 3.468,
        rcore_ohm: 1e18,
        cp_f: 3.848e-12,
    };
    json!({
        "schema_version":"recant.em3d_resonator.v1",
        "domain":"wound_coil_1mhz","id":"a","verified_by_exact_pde":true,
        "f_hz":1e6,"l_h":coil.l_h,"r_ac_ohm":coil.rac_ohm,"r_dc_ohm":0.676,
        "c_p_f":coil.cp_f,"q_eff":coil.port_q(1e6),"q_eff_basis":"port_with_cp",
        "q_winding":TAU*1e6*coil.l_h/coil.rac_ohm,"q_thermal_derated":338.,
        "f_srf_hz":1./(TAU*(coil.l_h*coil.cp_f).sqrt()),"solver_err_pct":1.157
    })
}

fn bundle(entries: Vec<Value>) -> Value {
    json!({"schema_version":"recant.em3d_resonator.v1","entries":entries})
}

#[test]
fn port_basis_does_not_add_core_loss() {
    let e = entry();
    let c = load(&e, None, 27.).unwrap();
    assert_eq!(c.rcore_ohm, 1e15);
    assert!((c.port_q(1e6) / e["q_eff"].as_f64().unwrap() - 1.).abs() < 1e-6);
}

fn with_core(before: bool) -> (Coil, f64) {
    let mut e = entry();
    let mut c = load(&e, None, 27.).unwrap();
    c.rcore_ohm = 4e5;
    if before {
        c.cp_f = 0.;
        e["q_eff_basis"] = "winding_before_cp".into();
    }
    let q = c.port_q(1e6);
    e["q_eff"] = q.into();
    let got = load(&e, None, 27.).unwrap();
    assert!((got.rcore_ohm / 4e5 - 1.).abs() < 1e-9);
    (got, q)
}

#[test]
fn core_resistance_from_port_admittance() {
    let (c, q) = with_core(false);
    assert!((c.port_q(1e6) / q - 1.).abs() < 1e-9);
}

#[test]
fn winding_basis_excludes_cp() {
    let (c, q) = with_core(true);
    assert!(c.port_q(1e6) < q);
}

#[test]
fn enforce_domain_on_both_shapes() {
    for domain in [Value::Null, json!("htree"), json!("interposer_spiral")] {
        let mut e = entry();
        e["domain"] = domain;
        assert!(load(&e, None, 27.).is_err());
        for id in [None, Some("a")] {
            assert!(load(&bundle(vec![e.clone()]), id, 27.).is_err());
        }
    }
}

#[test]
fn invalid_measurements_fail() {
    for (key, bad) in [
        ("f_hz", json!([null, 2e6, 0.99e6])),
        ("l_h", json!([-1, "1", true, null])),
        ("solver_err_pct", json!([null, -1, 5.01])),
        ("q_thermal_derated", json!([null, 0])),
        ("q_winding", json!([200, null])),
        ("q_eff_basis", json!([null, "port_with_cp_at_25c"])),
        ("q_eff", json!([900])),
        ("r_dc_ohm", json!([4])),
        ("f_srf_hz", json!([9e6])),
        ("verified_by_exact_pde", json!(["true", false])),
        ("schema_version", json!([null])),
        ("coil_id", json!(["b"])),
    ] {
        for x in bad.as_array().unwrap() {
            let mut e = entry();
            e[key] = x.clone();
            assert!(load(&e, None, 27.).is_err(), "{key}={x}");
        }
    }
}

#[test]
fn selection_and_legacy_ids() {
    let a = entry();
    let mut b = a.clone();
    b["id"] = "b".into();
    let mut tree = a.clone();
    tree["domain"] = "htree".into();
    load(&bundle(vec![a.clone(), tree]), None, 27.).unwrap();
    let mut doc = bundle(vec![a.clone(), b.clone()]);
    load(&doc, Some("b"), 27.).unwrap();
    assert!(load(&doc, None, 27.).is_err());
    assert!(load(&doc, Some("missing"), 27.).is_err());
    assert!(load(&a, Some("missing"), 27.).is_err());
    assert!(load(&bundle(vec![a.clone(), a.clone()]), Some("a"), 27.).is_err());
    doc["resonators"] = json!([a]);
    assert!(load(&doc, None, 27.).is_err());
    doc.as_object_mut().unwrap().remove("entries");
    load(&doc, None, 27.).unwrap();
    doc["resonators"][0].as_object_mut().unwrap().remove("id");
    doc["resonators"][0]["coil_id"] = "legacy".into();
    load(&doc, Some("legacy"), 27.).unwrap();
}

#[test]
fn native_export_and_one_percent_q_perturbations() {
    let doc = recant_em3d::interface_b::export().unwrap();
    assert_eq!(coils::check(&doc).unwrap(), 16);
    assert!(load(&doc, None, 27.).is_err());
    for e in doc["entries"].as_array().unwrap() {
        let id = e["id"].as_str();
        let mut single = e.clone();
        single["schema_version"] = doc["schema_version"].clone();
        let result = load(&single, id, 27.);
        if e["domain"] == "wound_coil_1mhz" {
            let c = result.unwrap();
            assert_eq!(c.rcore_ohm, 1e15);
            assert!((c.port_q(1e6) / e["q_eff"].as_f64().unwrap() - 1.).abs() < 1e-6);
        } else {
            assert!(result.is_err());
        }
    }
    for factor in [1.01, 0.99] {
        for field in ["q_eff", "q_winding"] {
            let mut changed = doc.clone();
            changed["entries"][0][field] =
                (doc["entries"][0][field].as_f64().unwrap() * factor).into();
            assert!(load(&changed, doc["entries"][0]["id"].as_str(), 27.).is_err());
        }
    }
}

fn idle() -> Trace {
    Trace::new(
        ["time", "init", "ld", "d_ck0", "d_ck1", "d_ck2", "d_ck3"]
            .into_iter()
            .map(|s| {
                (
                    s.into(),
                    if s == "time" {
                        vec![0., 1e-4]
                    } else {
                        vec![0., 0.]
                    },
                )
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn same_path_edits_recompute_settings() {
    let path = std::env::temp_dir().join(format!("vlab-{}-winding.json", std::process::id()));
    let mut c = case();
    c["coil_json"] = json!(path);
    let mut e = entry();
    let evaluate = |entry: &Value| {
        std::fs::write(&path, entry.to_string()).unwrap();
        analyze(&idle(), &c).unwrap()["settings_sha256"].clone()
    };
    let first = evaluate(&e);
    assert_eq!(evaluate(&e), first);
    e["q_eff"] = 300.into();
    let second = evaluate(&e);
    assert_ne!(second, first);
    e["q_thermal_derated"] = 1.into();
    assert_ne!(evaluate(&e), second);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn cached_pass_from_old_analysis_cannot_override_remeasurement() {
    let config =
        json!({"case":case(),"passed":true,"analysis_sha256":"old","verdicts":{"window":true}});
    let out = analyze(&idle(), &config).unwrap();
    assert_eq!(out["verdicts"]["window"], false);
    assert_eq!(out["passed"], false);
}

#[test]
fn same_deck_different_stability_limits() {
    let mut c = case();
    c["stimulus"] = "active".into();
    c["endurance_required"] = false.into();
    let a = analyze(&idle(), &c).unwrap();
    c["endurance_required"] = true.into();
    let b = analyze(&idle(), &c).unwrap();
    c["quad_limit_deg"] = 5.into();
    let d = analyze(&idle(), &c).unwrap();
    assert!(a["verdicts"].get("tank_stable").is_none());
    assert_eq!(b["verdicts"]["tank_stable"], false);
    assert_ne!(a["settings_sha256"], b["settings_sha256"]);
    assert_ne!(b["settings_sha256"], d["settings_sha256"]);
}

#[test]
fn calibration_requires_complete_pass() {
    let out = json!({"passed":true,"verdicts":{"calibration":true,"logic":true,"energy":true},
    "ports":[{"C_pF":116.},{"C_pF":104.},{"C_pF":105.},{"C_pF":94.}]});
    assert_eq!(trim(&out).unwrap(), [0., 12., 11., 22.]);
    for (key, bad) in [
        ("passed", json!(false)),
        ("passed", Value::Null),
        ("verdicts", json!({"calibration":true})),
        ("verdicts", json!({})),
        (
            "verdicts",
            json!({"energy":false,"logic":true,"calibration":true}),
        ),
    ] {
        let mut altered = out.clone();
        altered[key] = bad;
        assert!(trim(&altered).is_err());
    }
}

#[test]
fn extracted_zero_load_covers_all_four_phases() {
    let mut devices = Vec::new();
    for gate in ["ld", "ldb"] {
        for k in 0..4 {
            for bit in 0..18 {
                let alternate = match k {
                    1 => bit % 6 >= 2,
                    3 => (2..=4).contains(&(bit % 6)),
                    _ => false,
                };
                let cell = usize::from(alternate);
                devices.push((
                    format!("x{k}b{bit:02}c{cell}z0h"),
                    gate,
                    format!("s{k}_int"),
                ));
            }
        }
    }
    let check = |items: &[(String, &str, String)]| {
        check_zero_load(items.iter().map(|(d, g, s)| (d.as_str(), *g, s.as_str())))
    };
    check(&devices).unwrap();
    assert!(check(&devices[1..]).is_err());
    devices[0].0 = "x0b00c0z1h".into();
    assert!(check(&devices).is_err());
}

#[test]
fn selecting_one_winding_does_not_hide_an_invalid_certified_peer() {
    let mut other = entry();
    other["id"] = "b".into();
    other["q_winding"] = 1.into();
    assert!(load(&bundle(vec![entry(), other]), Some("a"), 27.).is_err());
}

#[test]
fn frozen_catalog_size_cannot_bypass_validation() {
    let mut doc = recant_em3d::interface_b::export().unwrap();
    let first = doc["entries"][0]["id"].as_str().unwrap().to_owned();
    load(&doc, Some(&first), 27.).unwrap();
    let last = doc["entries"].as_array_mut().unwrap().pop().unwrap();
    assert!(load(&doc, Some(&first), 27.).is_err());
    doc["entries"]
        .as_array_mut()
        .unwrap()
        .extend([last.clone(), last]);
    assert!(load(&doc, Some(&first), 27.).is_err());
}

#[test]
fn misspelled_gates_do_not_fall_back_to_defaults() {
    let mut settings = case();
    let required = settings
        .as_object_mut()
        .unwrap()
        .remove("endurance_required")
        .unwrap();
    settings["endurance_requird"] = required;
    for config in [settings.clone(), json!({"case":settings})] {
        let error = analyze(&idle(), &config).unwrap_err();
        assert!(error.to_string().contains("endurance_requird"));
    }
}

#[cfg(unix)]
#[test]
fn unbounded_devices_are_not_inputs() {
    assert!(Trace::load("/dev/zero").is_err());
    let mut settings = case();
    settings["coil_json"] = json!("/dev/zero");
    assert!(analyze(&idle(), &settings).is_err());
    assert!(cli::run(&["check-interface-b".into(), "/dev/zero".into()]).is_err());
}

#[test]
fn settings_sha256_is_key_order_and_float_spelling_invariant() {
    let base = case();
    let entries: Vec<_> = base
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut reversed = serde_json::Map::new();
    for (k, v) in entries.into_iter().rev() {
        reversed.insert(k, v);
    }
    let a = analyze(&idle(), &base).unwrap();
    let b = analyze(&idle(), &Value::Object(reversed)).unwrap();
    assert_eq!(a["settings_sha256"], b["settings_sha256"]);

    let alt_text = base
        .to_string()
        .replace("1000000.0", "1e6")
        .replace("0.0002", "200e-6")
        .replace("1.8", "1.80");
    let alt: Value = serde_json::from_str(&alt_text).unwrap();
    let c = analyze(&idle(), &alt).unwrap();
    assert_eq!(a["settings_sha256"], c["settings_sha256"]);
}

#[test]
fn nonfinite_case_numbers_fail_closed() {
    let base = case().to_string();
    for bad_text in [
        base.replace("\"vdd\":1.8", "\"vdd\":1.8,\"quad_limit_deg\":1e999"),
        base.replace("\"vdd\":1.8", "\"vdd\":1e999"),
        base.replace("\"vdd\":1.8", "\"vdd\":1.8,\"vio\":1e999"),
        base.replace("[0.0,0.0,0.0,0.0]", "[0.0,1e999,0.0,0.0]"),
    ] {
        let doc: Value = serde_json::from_str(&bad_text).unwrap();
        assert!(analyze(&idle(), &doc).is_err(), "{bad_text}");
    }
}
