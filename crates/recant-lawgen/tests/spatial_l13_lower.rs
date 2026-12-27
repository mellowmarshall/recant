//! Run the entire catalog including non-power-of-two and full-width cases.

use recant_lawgen::spatial_l13_lower::{
    CAPACITIES, WIDTHS, generate_spatial_l13_lower_bend_laws, verify_spatial_l13_lower,
};
use std::{fs, process::Command};

#[test]
fn live_solver_and_rust_oracles_cover_every_bound() {
    let report = verify_spatial_l13_lower().unwrap();
    let json = report.json();
    let md = report.markdown();
    assert_eq!(json, report.json());
    assert_eq!(md, report.markdown());
    assert_eq!(
        json.matches(r#""theorem":"unsat","premises":"sat","boundary":"sat""#)
            .count(),
        210
    );
    assert_eq!(
        json.matches(r#""mutant":"sat","replayed":true,"counterexample":{"#)
            .count(),
        210
    );
    assert_eq!(md.matches("| unsat | sat | sat | sat |").count(), 210);
    for n in CAPACITIES {
        for w in WIDTHS {
            let prefix = format!(r#""capacity":{n},"width":{w},"#);
            assert_eq!(json.matches(&format!("{prefix}\"theorem\"")).count(), 14);
            let equations = 34 * n * n + 16 * n;
            assert!(json.contains(&format!("{prefix}\"rust_checked\":{equations}")));
            assert!(md.contains(&format!("| {n} | {w} | {equations} |")));
        }
    }
}

#[test]
fn bend_proofs_when_installed() {
    for n in CAPACITIES {
        for w in WIDTHS {
            let g = generate_spatial_l13_lower_bend_laws(n, w).unwrap();
            let dir = std::env::temp_dir().join(format!(
                "recant-lawgen-lower-{}-{n}-{w}",
                std::process::id()
            ));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("LAWS.bend"), g.laws).unwrap();
            fs::write(dir.join("PROOF.bend"), g.proofs).unwrap();
            let output = Command::new("bend")
                .arg("PROOF.bend")
                .current_dir(&dir)
                .output();
            fs::remove_dir_all(dir).unwrap();
            if matches!(&output,Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
                eprintln!("Bend unavailable. The Rust oracle checks all equations.");
                return;
            }
            let output = output.unwrap();
            assert!(output.status.success(), "N={n} W={w}: {output:?}");
        }
    }
}
