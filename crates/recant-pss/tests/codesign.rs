#![doc = "Exercise the coupled solver through the installed command interface."]
use serde_json::json;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant-pss"));
    cmd.current_dir(root).arg("codesign");
    cmd
}

fn reject(cmd: &mut Command, message: &str) {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains(message) && !error.contains("panicked"),
        "{error}"
    );
}

#[test]
fn invalid_arguments_do_not_start_a_simulation() {
    let work = tempdir().unwrap();
    let root = work.path();
    for value in ["0", "-1", "NaN", "inf", "1e310", "500", "a"] {
        reject(cli(root).args(["--freq-mhz", value]), "frequency");
    }
    for key in ["--freq-mhz", "--plane", "--lab-root"] {
        reject(cli(root).arg(key), "missing value");
    }
    reject(cli(root).args(["--plane", "thin"]), "expected keepout");
    reject(
        cli(root).args(["--plane", "both", "--plane", "solid"]),
        "repeated",
    );
    reject(cli(root).args(["--foo", "bar"]), "unknown");
    reject(&mut cli(root), "missing TT GF180 LUT");
    assert_eq!(root.read_dir().unwrap().count(), 0);
}

#[test]
fn codesign_remains_a_valid_workspace_name() {
    let work = tempdir().unwrap();
    let root = work.path();
    fs::create_dir(root.join("codesign")).unwrap();
    reject(
        cli(root).args(["fredkin", "--steps", "1"]),
        "invalid voltage, steps, seeds or device count",
    );
}

#[test]
fn fail_closed_before_reading_the_tables() {
    let work = tempdir().unwrap();
    let root = work.path();
    let db = root.join("lab.db");
    reject(cli(root).args(["--lab-root", "."]), "lab screening failed");
    for file in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let mirror = root.join(file);
        fs::write(&mirror, "{}\n").unwrap();
        reject(&mut cli(root), "rebuild");
        assert!(!db.exists());
        fs::remove_file(mirror).unwrap();
    }
    fs::write(&db, "corrupt").unwrap();
    reject(&mut cli(root), "lab screening failed");
    reject(cli(root).args(["--lab-root", "."]), "lab screening failed");
}

#[test]
fn cold_dead_card_and_exact_hot_failure_block_matching_frequency() {
    let work = tempdir().unwrap();
    let root = work.path();
    for dead in [true, false] {
        let lab = tempdir().unwrap();
        if dead {
            recant_lab::log_card(
                lab.path(),
                json!({
                    "card_id":"D","domain":"simulation","kind":"DEAD","title":"Cold supply",
                    "summary":"Check the clock","reopen_condition":"Measure the new supply",
                    "measured":{"match_rules":[{"all":[
                        {"field":"circuit","eq":"fredkin"},{"field":"corner","eq":"SS"},
                        {"field":"vdd_v","eq":1.9},{"field":"f_clk_hz","eq":50000000},
                        {"field":"temp_c","eq":-40},{"field":"pass_nm","eq":500}
                    ]}]}
                }),
                None,
            )
            .unwrap();
        } else {
            recant_lab::log_run(
                lab.path(),
                json!({
                    "run_id":"hot","domain":"simulation","verdict":"FAIL",
                    "params":{"clamp_length_nm":1000,"keeper_nm":280,"pass_nm":500,
                        "clamp_mv":0,"shifted":false,"a3_a1":0,"trough_mv":0,
                        "circuit":"fredkin","vdd_v":1.9,"f_clk_hz":50000000,
                        "pdk":"gf180","corner":"FF","temp_c":125}
                }),
                &[],
                None,
            )
            .unwrap();
        }
        let mut run = cli(root);
        run.arg("--lab-root").arg(lab.path());
        reject(&mut run, "missing TT GF180 LUT");
        reject(run.args(["--freq-mhz", "50"]), "blocked baseline");
    }
}

#[test]
fn fractional_mhz_rounds_to_exact_integer_hz_for_dead_cards() {
    let work = tempdir().unwrap();
    let root = work.path();
    for (mhz, hz, other_mhz) in [
        ("16.1", 16_100_000_u64, "16.2"),
        ("4.1", 4_100_000_u64, "4.2"),
        ("8.2", 8_200_000_u64, "8.3"),
    ] {
        let lab = tempdir().unwrap();
        recant_lab::log_card(
            lab.path(),
            json!({
                "card_id":"FREQ","domain":"simulation","kind":"DEAD",
                "title":"Fractional MHz dead point","summary":"Exact integer Hz match",
                "reopen_condition":"Re-measure frequency",
                "measured":{"match_rules":[{"all":[{"field":"f_hz","eq":hz}]}]}
            }),
            None,
        )
        .unwrap();
        reject(
            cli(root)
                .args(["--freq-mhz", mhz, "--lab-root"])
                .arg(lab.path()),
            "blocked baseline",
        );
        reject(
            cli(root)
                .args(["--freq-mhz", other_mhz, "--lab-root"])
                .arg(lab.path()),
            "missing TT GF180 LUT",
        );
    }
}

#[test]
fn family_and_plane_dead_card_blocks_only_matching_point() {
    use recant_em3d::{Family, ReferencePlane};
    use recant_pss::codesign::{CoilSource, evaluate_coupled};

    let work = tempdir().unwrap();
    let root = work.path();
    let lab = tempdir().unwrap();
    recant_lab::log_card(
        lab.path(),
        json!({
            "card_id":"PKG-SOLID","domain":"simulation","kind":"DEAD",
            "title":"Package over solid plane","summary":"Blocked package solid point",
            "reopen_condition":"Increase copper clearance",
            "measured":{"match_rules":[{"all":[
                {"field":"family","eq":"Package"},
                {"field":"plane","eq":"solid"}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let solid_pkg = ReferencePlane::SolidCopper {
        height_m: 250e-6,
        thickness_m: 35e-6,
    };
    let solid_board = ReferencePlane::SolidCopper {
        height_m: 1.6e-3,
        thickness_m: 35e-6,
    };
    let blocked = evaluate_coupled(
        root,
        10e6,
        CoilSource::Qualified {
            family: Family::Package,
            plane: solid_pkg,
        },
        Some(lab.path()),
    )
    .unwrap_err();
    assert!(blocked.contains("blocked"), "{blocked}");

    for clear_source in [
        CoilSource::Qualified {
            family: Family::Air,
            plane: solid_board,
        },
        CoilSource::Qualified {
            family: Family::Pcb,
            plane: solid_board,
        },
        CoilSource::Qualified {
            family: Family::Package,
            plane: ReferencePlane::KeepOut,
        },
    ] {
        let err = evaluate_coupled(root, 10e6, clear_source, Some(lab.path())).unwrap_err();
        assert!(err.contains("missing TT GF180 LUT"), "{err}");
    }

    let solid_lab = tempdir().unwrap();
    recant_lab::log_card(
        solid_lab.path(),
        json!({
            "card_id":"SOLID-ONLY","domain":"simulation","kind":"DEAD",
            "title":"Solid plane dead","summary":"Block solid plane",
            "reopen_condition":"Re-measure",
            "measured":{"match_rules":[{"all":[{"field":"plane","eq":"solid"}]}]}
        }),
        None,
    )
    .unwrap();
    reject(
        cli(root)
            .args(["--plane", "solid", "--lab-root"])
            .arg(solid_lab.path()),
        "blocked all codesign points",
    );
    reject(
        cli(root)
            .args(["--plane", "keepout", "--lab-root"])
            .arg(solid_lab.path()),
        "missing TT GF180 LUT",
    );
}

#[test]
fn codesign_help_flags_exit_zero_and_missing_lab_notice_is_neutral() {
    let work = tempdir().unwrap();
    let root = work.path();
    let short = cli(root).arg("-h").output().unwrap();
    let long = cli(root).arg("--help").output().unwrap();
    let after_opt = cli(root).args(["--freq-mhz", "10", "-h"]).output().unwrap();
    for out in [&short, &long, &after_opt] {
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stderr.is_empty());
        let text = String::from_utf8(out.stdout.clone()).unwrap();
        assert!(
            text.contains("recant-pss codesign")
                && text.contains("--freq-mhz")
                && text.contains("--plane")
                && text.contains("--lab-root"),
            "{text}"
        );
        assert!(!text.contains("recant-pss discover"), "{text}");
    }
    assert_eq!(short.stdout, long.stdout);
    assert_eq!(short.stdout, after_opt.stdout);
    reject(cli(root).arg("-x"), "unknown");

    let no_lab = cli(root).output().unwrap();
    assert_eq!(no_lab.status.code(), Some(1));
    let stderr = String::from_utf8(no_lab.stderr).unwrap();
    assert!(
        stderr.contains("Proceeding without lab retry screening"),
        "{stderr}"
    );
    assert!(!stderr.contains("Discovery will skip"), "{stderr}");
}

#[cfg(unix)]
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: requires ngspice 45.2, GF180MCU and Python with NumPy for LUT preparation"]
fn discovery_to_standalone_codesign() {
    use serde_json::Value;
    use std::{env, os::unix::fs::symlink, path::PathBuf};

    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let tools = env::var_os("RECANT_TOOLS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(include_str!("../../../config/tools-dir").trim()));
    symlink(tools.join("bin/ngspice"), root.join("ngspice")).unwrap();
    for name in ["design.ngspice", "sm141064.ngspice"] {
        symlink(
            tools.join("pdk/gf180mcuD/models/ngspice").join(name),
            root.join(name),
        )
        .unwrap();
    }
    let prepare = Command::new(env!("CARGO_BIN_EXE_recant-pss"))
        .arg("discover")
        .arg(root)
        .args(["fredkin", "--budget", "2", "--top", "1"])
        .output()
        .unwrap();
    assert!(
        prepare.status.success(),
        "{}",
        String::from_utf8_lossy(&prepare.stderr)
    );
    let data: Value = serde_json::from_slice(&prepare.stdout).unwrap();
    assert_eq!(data["baseline"].as_array().unwrap().len(), 3);
    recant_lab::init(root).unwrap();
    let run = |args: &[&str]| {
        let out = cli(root).args(args).env("PATH", "").output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!["null", "NaN", "Inf"].iter().any(|s| text.contains(s)));
        text
    };
    let text = run(&[]);
    assert_eq!(
        text,
        run(&["--lab-root", ".", "--plane", "both", "--freq-mhz", "10"])
    );
    let report: Value = serde_json::from_str(&text).unwrap();
    let rows = report["points"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    let num = |v: &Value| v.as_f64().unwrap();
    for pair in rows.as_chunks::<2>().0 {
        let [keep, solid] = pair;
        assert_eq!(keep["geometry"], solid["geometry"]);
        assert!(num(&keep["q_eff"]) > num(&solid["q_eff"]));
        assert_eq!(keep["r_plane_ohm"], 0.);
        assert!(num(&solid["r_plane_ohm"]) > 0.);
        for row in pair {
            let c = num(&row["c_res_f"]);
            let n = num(&row["n_cores"]);
            let w = std::f64::consts::TAU * 10e6;
            assert!((w * w * num(&row["l_eff_nh"]) * 1e-9 * c - 1.).abs() < 1e-12);
            let mut max_load = 0_f64;
            for (i, corner) in ["TT", "SS", "FF"].iter().enumerate() {
                let r = &row["corners"][i];
                assert_eq!(r["corner"], *corner);
                assert_eq!(r["bit_errors"], 0);
                assert_eq!(r["bits"], 9);
                assert!(num(&r["phase_margin_deg"]) > 0.);
                for k in 0..4 {
                    let load = num(&r["c_clk_f"][k]);
                    let trim = num(&r["c_trim_f"][k]);
                    max_load = max_load.max(load);
                    assert!(load > 0. && trim >= 0. && ((n * load + trim) / c - 1.).abs() < 1e-12);
                }
                let tank = num(&r["e_tank_fj"]);
                let rms = w * c * 0.95 / 2_f64.sqrt();
                assert_eq!(rms, num(&row["i_reactive_rms_a"]));
                let r_equiv = w * num(&row["l_eff_nh"]) * 1e-9 / num(&row["q_eff"]);
                assert!((4. * rms * rms * r_equiv / 10e6 / n * 1e15 / tank - 1.).abs() < 1e-12);
                let total = num(&r["e_total_fj"]);
                assert_eq!(num(&r["e_core_fj"]) + tank, total);
                assert_eq!(
                    num(&r["cmos_ref_fj"]) / total,
                    num(&r["system_advantage_x"])
                );
                assert!(
                    num(&solid["corners"][i]["e_tank_fj"]) > num(&keep["corners"][i]["e_tank_fj"])
                );
            }
            assert_eq!(n, (c / max_load).floor());
        }
    }
    let wound: Value =
        serde_json::from_str(&run(&["--freq-mhz", "1", "--plane", "keepout"])).unwrap();
    let entries = &wound["points"].as_array().unwrap()[3..];
    assert_eq!(entries.len(), 6);
    for row in entries {
        assert_eq!(row["source"]["kind"], "interface_b");
        assert_eq!(row["f_hz"], 1e6);
        assert!(num(&row["srf_mhz"]) > 2.);
    }
    let copper: Value = serde_json::from_str(&run(&["--plane", "solid"])).unwrap();
    assert_eq!(copper["points"], json!([rows[1], rows[3], rows[5]]));
}
