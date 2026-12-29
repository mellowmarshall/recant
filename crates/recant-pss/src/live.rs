use crate::{parse, run};
use recant_netlist::asta_ingest::lib_from_engine1_json;
use std::{env, fs, os::unix::fs::symlink, path::PathBuf};

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: requires ngspice 45.2, GF180MCU and Python with NumPy"]
fn gf180_pss_and_troughs() {
    let tools = env::var_os("RECANT_TOOLS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(include_str!("../../../config/tools-dir").trim()));
    let root = env::temp_dir().join(format!("recant-pss-{}", std::process::id()));
    let spice = tools.join("bin/ngspice");
    assert!(spice.is_file(), "missing ngspice at {}", spice.display());
    fs::create_dir(&root).unwrap();
    symlink(spice, root.join("ngspice")).unwrap();
    for name in ["design.ngspice", "sm141064.ngspice"] {
        symlink(
            tools.join("pdk/gf180mcuD/models/ngspice").join(name),
            root.join(name),
        )
        .unwrap();
    }
    let asta = root.join("fredkin.json");
    let invoke = |args: &[&str]| {
        let cli = [root.to_str().unwrap()]
            .into_iter()
            .chain(args.iter().copied())
            .map(String::from);
        run(parse(cli).unwrap()).unwrap()
    };
    let characterize = |options: &[&str]| {
        let mut args = vec!["fredkin", "--live", "--asta", asta.to_str().unwrap()];
        args.extend_from_slice(options);
        let orbit = invoke(&args);
        let data = lib_from_engine1_json(&fs::read_to_string(&asta).unwrap());
        (orbit.quad_phase_err_deg, data)
    };
    for options in [&[][..], &["--tank"][..]] {
        let (skew, data) = characterize(options);
        let (_, payload) = data.unwrap();
        let cell = &payload.cells[0];
        assert_eq!(cell.name, "q2_fredkin");
        assert_eq!(cell.phase_err_deg, skew);
        if !options.is_empty() {
            assert!((0.88..0.90).contains(&skew));
        }
    }
    let (skew, rejected) = characterize(&["--tank", "--copies", "12", "--steps", "384"]);
    assert!(skew > 5.);
    assert!(rejected.err().unwrap().contains("phase_err_deg"));
    for cell in ["xor", "weak"] {
        let [baseline, safe, deep] = ["0", "-0.02", "-0.15"].map(|trough| {
            invoke(&[cell, "--trough", trough, "--live", "--intervals", "32"]).ledger
        });
        if cell == "weak" {
            assert!(safe.reverse > baseline.reverse);
            assert!(deep.reverse > 0.5 * deep.core);
            assert!(deep.core > 5. * baseline.core);
        } else {
            invoke(&[cell, "--trough", "-0.25", "--live", "--intervals", "32"]);
        }
    }
    fs::remove_dir_all(root).unwrap();
}
