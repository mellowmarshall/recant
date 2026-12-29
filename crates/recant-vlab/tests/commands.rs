#![doc = "Exercise the public virtual lab binary."]
use serde_json::{Value, json};
use std::process::Command;
use std::{collections::BTreeMap, f64::consts::TAU, fs, path::Path};

#[test]
fn built_in_check_uses_native_catalog() {
    let output = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .arg("self-check")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["entries"], 16);
    assert_eq!(result["passed"], true);
}

const RAC: f64 = 1.3834021811458608;
const RCORE: f64 = 437433.9900759827;
const CORE_W: f64 = 1.799e-3;
const SAMPLES: usize = 16;

fn settings(tag: &str) -> Value {
    json!({
        "tag":tag,"vdd":1.8,"freq_hz":1e6,"cycles":16,"enable_s":0.,"ramp_s":0.,
        "launch":"oneshot","reverse_s":1.0,"endurance_required":false,"stimulus":"active",
        "tank":"four","coil":"rm8","coil_h":196.0942098469572e-6,"coil_loss":1.0,"corner":"TT",
        "coupling":0.95,"interwinding_pf":6.0,"board_pdn":false,"supply_ohm":0.15,
        "supply_h":20e-9,"bulk_esr_ohm":0.5,"bulk_f":47e-9,"vio_ohm":0.1,
        "star_ohm":1e6,"star_drive_ohm":0.0,"star_release_s":0.0,"trace_mm":10.0,
        "jumper":false,"board_trim_pf":[0.,0.,0.,0.],"drive":false,"drive_ohm":50.,
        "shunt_ohm":10.,"probes":[],"aggressor":false,"crossbar":false,"wire_mm":2.,
        "wire_pitch_mm":0.4,"wire_ohm":0.08,"epad":false,"decap_core_pf":100.,"decap_pilot_pf":50.
    })
}

fn losses_w() -> [(&'static str, f64); 6] {
    let mean_square = 0.5 * (TAU / (2 * SAMPLES) as f64).cos().powi(2);
    [
        ("pdn", 2. * 1.8 * 1.8 / 1e6),
        ("star_divider", 2. * 0.9 * 0.9 / 1e6),
        ("trace_copper", 4. * 0.0005 * 0.0005 / 0.01),
        ("bond_copper", 0.001 * 0.001 / 0.08),
        ("coil_copper", 4. * mean_square * 0.01 * 0.01 / RAC),
        ("coil_core", 4. * mean_square * 0.9 * 0.9 / RCORE),
    ]
}

#[derive(Clone, Copy)]
enum Fault {
    None,
    CrestDroop,
    Quadrature,
}

fn active_word(cycle: usize) -> u32 {
    let [a, b, c] = [[0, 0, 0], [2, 3, 15], [1, 5, 2]][cycle % 3];
    let advance = 4 * (cycle / 3) as u32;
    let lane = |v: u32| (v + advance) & 15;
    0x30420 | (lane(a) << 12) | (lane(b) << 6) | lane(c)
}

fn sample(step: usize, battery_a: f64, fault: Fault, all_zero: bool) -> BTreeMap<String, f64> {
    let mut data = BTreeMap::new();
    for (v, names) in [
        (
            0.,
            "pgnd i(vio) i(ven) i(vos) i(vbu) i(vboot) i(vioa) i(vcl_io) i(vcl_core) i(vcl_pil)",
        ),
        (0., "i(vesd_obs) i(vesd_dat) i(vesd_star)"),
        (
            1.8,
            "vbatp vbrd b_en en b_vcore b_vpil d_vpil dcx_vpil b_obs b_dat d_obs d_dat",
        ),
        (3.3, "viop b_vio d_vio dcx_vio"),
        (0.9, "star b_star d_star"),
        (1.799, "d_vcore dcx_vcore"),
        (0.001, "i(vam)"),
        (-battery_a, "i(vbat)"),
        (if step < 4 { 1.8 } else { 0. }, "init ld"),
    ] {
        for name in names.split_whitespace() {
            data.insert(name.to_owned(), v);
        }
    }
    let mut wire = |pin: usize, voltage| {
        data.insert(format!("w{pin}"), voltage);
        data.insert(format!("i(lw{pin})"), 0.);
    };
    for pin in [2, 11, 28, 35, 40] {
        wire(pin, 0.);
    }
    for pin in [1, 3, 4, 29] {
        wire(pin, 1.8);
    }
    wire(7, 3.3);
    wire(20, 3.3);
    wire(30, 0.9);
    for (k, pin) in [38, 36, 33, 31].into_iter().enumerate() {
        let mut angle = TAU * ((step % SAMPLES) as f64 / SAMPLES as f64 - 0.5 - k as f64 / 4.);
        if matches!(fault, Fault::Quadrature) && k == 1 {
            angle -= 20_f64.to_radians();
        }
        let mut swing = 0.9 * angle.sin();
        if matches!(fault, Fault::CrestDroop) && k == 2 && step >= 20 * SAMPLES && swing > 0. {
            swing *= 0.96;
        }
        let clock = 0.9 + swing;
        let drop = 0.01 * angle.cos();
        for node in ["cj", "pt_ck", "b_ck", "d_ck", "tk", "pt_tk", "cog"] {
            data.insert(format!("{node}{k}"), clock);
        }
        for node in ["b_tk", "d_tk"] {
            data.insert(format!("{node}{k}"), clock - 0.0005);
        }
        for (number, v) in [(pin, clock - 0.0005), (pin + 1, clock)] {
            data.insert(format!("w{number}"), v);
            data.insert(format!("i(lw{number})"), 0.);
        }
        for meter in ["lpt_tk", "lpt_ck", "vact", "vclk", "vesd_tk", "vesd_ck"] {
            data.insert(format!("i({meter}{k})"), 0.);
        }
        data.insert(format!("cz{k}"), 0.9 + drop);
        data.insert(format!("i(lt{k})"), drop / RAC);
        data.insert(format!("i(vrct{k}m)"), (clock - 0.9) / RCORE);
    }
    let word = if all_zero {
        0
    } else {
        active_word((step / SAMPLES).saturating_sub(8))
    };
    for bit in 0..18 {
        let high = word >> (17 - bit) & 1;
        for rail in 0..2 {
            data.insert(
                format!("x0b{bit:02}c0z{rail}h"),
                if high == rail { 1.8 } else { 0. },
            );
        }
    }
    data
}

fn capture(scale: f64, cycles: usize, fault: Fault, all_zero: bool) -> Vec<u8> {
    let power = CORE_W + losses_w().iter().map(|(_, watts)| watts).sum::<f64>();
    let amps = scale * power / 1.8;
    let points = cycles * SAMPLES + 1;
    let first = sample(0, amps, fault, all_zero);
    let mut header = format!(
        "Title: transient\nFlags: real\nNo. Variables: {}\nNo. Points: {points}\nVariables:\n0 time time\n",
        first.len() + 1
    );
    for (i, name) in first.keys().enumerate() {
        let signal = if name.starts_with("i(") {
            format!("{name} current")
        } else {
            format!("v({name}) voltage")
        };
        header.push_str(&format!("{} {signal}\n", i + 1));
    }
    header.push_str("Binary:\n");
    let mut bytes = header.into_bytes();
    for step in 0..points {
        bytes.extend((step as f64 * 1e-6 / SAMPLES as f64).to_le_bytes());
        for value in sample(step, amps, fault, all_zero).values() {
            bytes.extend(value.to_le_bytes());
        }
    }
    bytes
}

fn invoke(command: &str, paths: &[&Path], passed: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(i32::from(!passed)), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn analyze_and_replay_measure_energy_before_passing() {
    let root = std::env::temp_dir().join(format!("vlab-ledger-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut results = vec![];
    for (tag, scale, passed) in [("balanced", 1., true), ("excess", 2., false)] {
        let raw = root.join(format!("{tag}.raw"));
        let config = root.join(format!("{tag}.json"));
        fs::write(&config, settings(tag).to_string()).unwrap();
        fs::write(&raw, capture(scale, 16, Fault::None, false)).unwrap();
        let result = invoke("analyze", &[&raw, &config], passed);
        assert_eq!(invoke("replay", &[&raw], passed), result);
        assert_eq!(result["passed"], passed);
        assert_eq!(
            result["verdicts"],
            json!({"launch":true,"edges":true,"logic":true,"energy":passed})
        );
        assert_eq!(result["window_cycles"], 7);
        let energy = &result["energy"];
        for (term, watts) in losses_w() {
            let actual = energy["loss"][term].as_f64().unwrap();
            assert!(
                (actual / (watts * 7e-6) - 1.).abs() < 1e-9,
                "{term} {actual}"
            );
        }
        assert!((energy["ports_J"].as_f64().unwrap() / (CORE_W * 7e-6) - 1.).abs() < 1e-9);
        for key in ["residual_pct", "residual_bat_pct"] {
            let expected = if passed { 0. } else { 50. };
            assert!((energy[key].as_f64().unwrap() - expected).abs() < 1e-9);
        }
        results.push(result);
        assert_eq!(invoke("replay", &[&root], passed), json!(results));
    }
    for entry in fs::read_dir(&root).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

#[test]
fn analyze_and_replay_require_endurance_for_active_and_zero_stimuli() {
    let root = std::env::temp_dir().join(format!("vlab-endurance-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for (tag, fault, stimulus, endurance_required, failure) in [
        ("healthy", Fault::None, "active", true, None),
        (
            "droop",
            Fault::CrestDroop,
            "active",
            true,
            Some("crest_droop"),
        ),
        (
            "drift",
            Fault::Quadrature,
            "active",
            true,
            Some("quadrature"),
        ),
        (
            "zero",
            Fault::Quadrature,
            "all_zero",
            false,
            Some("quadrature"),
        ),
    ] {
        let raw = root.join(format!("{tag}.raw"));
        let config = root.join(format!("{tag}.json"));
        let mut case = settings(tag);
        case["cycles"] = json!(112);
        case["endurance_required"] = json!(endurance_required);
        case["stimulus"] = json!(stimulus);
        fs::write(&config, case.to_string()).unwrap();
        fs::write(&raw, capture(1., 112, fault, stimulus == "all_zero")).unwrap();
        let passed = failure.is_none();
        let result = invoke("analyze", &[&raw, &config], passed);
        assert_eq!(invoke("replay", &[&raw], passed), result);
        assert_eq!(result["window_cycles"], 103);
        assert_eq!(result["passed"], passed, "{tag}");
        assert_eq!(result["tank_stable"], passed, "{tag}");
        assert_eq!(result["verdicts"]["tank_stable"], passed, "{tag}");
        assert_eq!(
            result["endurance_verified"],
            endurance_required && passed,
            "{tag}"
        );
        assert_eq!(
            result["stability_failures"],
            json!(failure.as_slice()),
            "{tag}"
        );
        assert_eq!(result["verdicts"]["logic"], true);
        assert_eq!(result["verdicts"]["energy"], true);
        fs::remove_file(raw).unwrap();
        fs::remove_file(config).unwrap();
    }
    fs::remove_dir(root).unwrap();
}
