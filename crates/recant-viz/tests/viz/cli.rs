//! The `recant-viz` binary.

use std::process::Command;

use recant_viz::page::html;
use recant_viz::report::{Options, Report};

use crate::xml::parse;

const BIN: &str = env!("CARGO_BIN_EXE_recant-viz");

#[test]
fn the_cli_writes_the_page_to_stdout_and_to_a_file() {
    let out = Command::new(BIN).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    let page = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        page,
        html(&Report::gather(Options::default()).unwrap()).unwrap()
    );
    parse(&page).unwrap();

    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("recant-viz-cli.html");
    let _ = std::fs::remove_file(&path);
    let st = Command::new(BIN)
        .args([
            "-o",
            path.to_str().unwrap(),
            "--cycles",
            "16",
            "--samples",
            "32",
            "--columns",
            "24",
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let file = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let o = Options {
        samples: 32,
        window: 16,
        columns: 24,
    };
    assert_eq!(file, html(&Report::gather(o).unwrap()).unwrap());
    let root = parse(&file).unwrap();
    // clock, 6 tank, 2 energy, 5 sweep, 2 TID, 6 ballast, 2 charge, 2 SPICE.
    assert_eq!(root.find("svg").len(), 1 + 6 + 2 + 5 + 2 + 6 + 2 + 2);
    let bins: Vec<&str> = root
        .find("svg")
        .iter()
        .filter_map(|s| s.attr("data-bin"))
        .collect();
    let pid = recant_viz::charge_run::ChargeRun::of(&recant_viz::charge_run::PROGRAMS[0]).unwrap();
    assert_eq!(bins[0], pid.bin(24).to_string());
}

#[test]
fn the_cli_refuses_bad_arguments() {
    for args in [
        &["--cycles", "0"][..],
        &["--columns", "0"],
        &["--samples", "x"],
        &["--cycles"],
        &["--bogus"],
    ] {
        let out = Command::new(BIN).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("usage: recant-viz"), "{err}");
    }
    let out = Command::new(BIN).arg("--help").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("usage: recant-viz"));
}
