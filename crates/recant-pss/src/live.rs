use crate::{parse, run};
use std::{env, fs, os::unix::fs::symlink, path::PathBuf};

#[test]
#[ignore = "audit: requires ngspice 45.2, GF180MCU and Python with NumPy"]
fn gf180_pss_and_troughs() {
    let tools = env::var_os("RECANT_TOOLS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(include_str!("../../../config/tools-dir").trim()));
    let root = env::temp_dir().join(format!("recant-pss-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let spice = tools.join("bin/ngspice");
    assert!(spice.is_file(), "missing ngspice at {}", spice.display());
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
    invoke(&["fredkin", "--live", "--asta", asta.to_str().unwrap()]);
    let (_, data) =
        recant_netlist::asta_ingest::lib_from_engine1_json(&fs::read_to_string(asta).unwrap())
            .unwrap();
    assert_eq!(data.cells[0].name, "q2_fredkin");
    for cell in ["xor", "weak"] {
        let [baseline, safe, deep] = ["0", "-0.02", "-0.15"]
            .map(|trough| invoke(&[cell, "--trough", trough, "--live", "--intervals", "32"]));
        if cell == "weak" {
            assert!(safe.reverse > baseline.reverse);
            assert!(deep.reverse > 0.5 * deep.core);
            assert!(deep.core > 5. * baseline.core);
        }
    }
    fs::remove_dir_all(root).unwrap();
}
