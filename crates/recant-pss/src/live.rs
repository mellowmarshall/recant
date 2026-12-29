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
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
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
    discovery_replay(root);
    weak_return(root);
}

fn discovery_replay(root: &std::path::Path) {
    use crate::{
        corners::{Bank, CORNERS},
        sizing::{BASE, Design},
    };
    let mut o = parse(
        [root.to_str().unwrap(), "xor", "--steps", "576"]
            .into_iter()
            .map(String::from),
    )
    .unwrap();
    let design = Design {
        third: -80,
        trough: -20,
        shifted: true,
        pass: 400,
        keeper: 350,
        ..BASE
    };
    o.cell = design.circuit(&o.cell).unwrap();
    let mut bank = Bank::default();
    bank.bind(root, &mut o.cell, 48).unwrap();
    let (energy, _) = crate::discover::measure(&mut o, &bank, true).unwrap();
    assert!(energy[2] > energy[1] && energy[1] > energy[0]);
    let ss = fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("discovery-SS-")
                && p.extension().is_some_and(|s| s == "lut")
        })
        .unwrap();
    let model = fs::read_to_string(ss.with_extension("models")).unwrap();
    assert!(crate::lut::load(&ss, &[model], 48, true, CORNERS[0].name).is_err());
    let original = fs::read(&ss).unwrap();
    let mut bad = original.clone();
    let end = bad.len() - 4;
    bad[end - 8..end].copy_from_slice(&(-1e-14_f64).to_le_bytes());
    let checksum = crate::lut::crc32(&bad[..end]);
    bad[end..].copy_from_slice(&checksum.to_le_bytes());
    fs::write(&ss, bad).unwrap();
    let mut retry = Bank::default();
    let err = retry.bind(root, &mut o.cell, 48).unwrap_err();
    assert!(err.contains("junction current sign"), "{err}");
    assert!(retry.tables.iter().all(Vec::is_empty));
    fs::write(ss, original).unwrap();
    retry.bind(root, &mut o.cell, 48).unwrap();
    assert!(retry.tables.iter().all(|t| t.len() == o.cell.models.len()));
}

fn weak_return(root: &std::path::Path) {
    use crate::{corners::TT, deck, lut, parity, reference, report, shooting};
    let mut o = parse(
        [root.to_str().unwrap(), "weak", "--trough", "-0.15"]
            .into_iter()
            .map(String::from),
    )
    .unwrap();
    o.corner = Some(TT);
    run(parse(
        [root.to_str().unwrap(), "weak"]
            .into_iter()
            .map(String::from),
    )
    .unwrap())
    .unwrap();
    let tables = lut::load(
        &root.join("weak-extended-48.lut"),
        &o.cell.models,
        48,
        true,
        "TT",
    )
    .unwrap();
    let [fixed, shifted] = [false, true].map(|shifted| {
        o.cell.shape(-0.15, 0., shifted).unwrap();
        let r = shooting::solve(&o.cell, &tables, o.steps).unwrap();
        let bits = parity::bits(&o.cell, &r.trace).unwrap();
        let (bytes, seconds) = deck::simulate(&o).unwrap();
        let g = reference::measure(&o, &bytes, seconds).unwrap();
        let p = parity::compare(&o, &r, &g).unwrap();
        assert!(p.core_pct.abs() <= 0.5);
        println!(
            "return shifted={shifted} {}",
            report::json(&o, &r, 0., 0., bits, Some((&g, &p)))
        );
        g.ledger
    });
    assert!(fixed.reverse > fixed.core * 0.5);
    assert!(shifted.reverse < fixed.reverse * 0.01);
    assert!(shifted.core < fixed.core * 0.2);
}
