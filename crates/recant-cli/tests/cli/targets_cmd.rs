#![doc = "Subprocess contracts for architecture discovery and selector parity."]

use crate::cli_json::Json;
use crate::script_flag::parse_json;
use crate::support::{TempDir, recant};
use crate::target_arch::json;
use recant_cli::args::HINT;
use recant_cli::args_flags::flag_values;
use recant_cli::exit::Exit;

fn output(args: &[&str]) -> String {
    let r = recant(args);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{args:?}: {r:?}");
    r.out
}

fn assert_key_order(raw: &str, keys: &[&str]) {
    let mut pos = 0;
    for k in keys {
        let needle = format!("\"{k}\":");
        let off = raw[pos..]
            .find(&needle)
            .unwrap_or_else(|| panic!("missing key {k:?} after {pos} in {raw}"));
        pos += off + needle.len();
    }
}

#[test]
fn table_is_aligned_and_repeatable() {
    let table = output(&["targets"]);
    assert_eq!(table, output(&["targets"]));
    assert_eq!(
        table,
        "Default target: pisa
Target   Alias            Phases  Family                    Commands                         Provenance
pisa     pisa-t                -  PISA-T reversible ISA     cost,opt,run,build,cgen          [A]
2lal     adiabatic-2lal        4  2LAL adiabatic CMOS       cost,opt,netlist,run,build,cgen  [I] UNCALIBRATED
s2lal    adiabatic-s2lal       8  S2LAL adiabatic CMOS      cost,opt,netlist,run,build,cgen  [I] UNCALIBRATED
rtwo     -                     8  RTWO resonant ring        physical preset only             [I] UNCALIBRATED
optical  optical-mzi           0  Passive optical MZI mesh  cost,opt,netlist,run,build,cgen  [I] UNCALIBRATED
native   native-host           -  Native CPU (C99)          cost,opt,run,build,cgen          [A]
[A] marks the analytical R-MIR static model. [I] UNCALIBRATED marks physical preset estimates.
opt means --opt (required for run, build and cgen). netlist indicates direct synthesis.
"
    );
}

#[test]
fn json_schema_order_and_physical_capabilities_are_stable() {
    let (text, d) = json(&["targets"], Exit::Ok);
    assert_eq!(d.keys(), ["default_target", "schema", "targets"]);
    assert_key_order(&text, &["schema", "default_target", "targets"]);
    assert_eq!(d.field("schema").as_str(), "recant.targets.v1");
    assert_eq!(d.field("default_target").as_str(), "pisa");
    let rows = d.field("targets").as_arr();
    let names: Vec<&str> = rows.iter().map(|r| r.field("name").as_str()).collect();
    assert_eq!(
        names,
        ["pisa", "2lal", "s2lal", "rtwo", "optical", "native"]
    );
    let aliases: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| {
            r.field("aliases")
                .as_arr()
                .iter()
                .map(Json::as_str)
                .collect()
        })
        .collect();
    assert_eq!(
        aliases,
        vec![
            vec!["pisa-t"],
            vec!["adiabatic-2lal"],
            vec!["adiabatic-s2lal"],
            vec![],
            vec!["optical-mzi"],
            vec!["native-host"],
        ]
    );
    let models: Vec<Option<&str>> = rows.iter().map(|r| r.field("model").as_opt_str()).collect();
    assert_eq!(
        models,
        [
            Some("pisa-t"),
            Some("adiabatic-2lal"),
            Some("adiabatic-2lal"),
            None,
            Some("optical-mzi"),
            Some("native-host"),
        ]
    );
    let phases: Vec<Option<i64>> = rows
        .iter()
        .map(|r| match r.field("phase_count") {
            Json::Null => None,
            Json::Int(n) => Some(*n),
            other => panic!("unexpected phase_count: {other:?}"),
        })
        .collect();
    assert_eq!(phases, [None, Some(4), Some(8), Some(8), Some(0), None]);

    let row_keys_sorted = [
        "adiabatic",
        "aliases",
        "commands",
        "family",
        "model",
        "name",
        "optical",
        "phase_count",
        "provenance",
    ];
    let first_row_at = text.find("\"targets\":").unwrap();
    let row_lines: Vec<&str> = text[first_row_at..]
        .lines()
        .filter(|l| l.trim_start().starts_with('{'))
        .collect();
    assert_eq!(row_lines.len(), rows.len());
    for line in row_lines {
        assert_key_order(
            line,
            &[
                "name",
                "aliases",
                "model",
                "phase_count",
                "family",
                "optical",
                "adiabatic",
                "commands",
                "provenance",
            ],
        );
    }
    for r in rows {
        assert_eq!(r.keys(), row_keys_sorted);
        let name = r.field("name").as_str();
        assert_eq!(r.field("optical").as_bool(), name == "optical");
        assert_eq!(
            r.field("adiabatic").as_bool(),
            matches!(name, "2lal" | "s2lal" | "rtwo")
        );
        let want_prov = if r.field("phase_count").is_null() {
            "[A]"
        } else {
            "[I] UNCALIBRATED"
        };
        assert_eq!(r.field("provenance").as_str(), want_prov);
        let mut want_cmds = vec!["cost", "opt", "run", "build", "cgen"];
        if matches!(name, "2lal" | "s2lal" | "optical") {
            want_cmds.insert(2, "netlist");
        }
        let cmds: Vec<&str> = r
            .field("commands")
            .as_arr()
            .iter()
            .map(Json::as_str)
            .collect();
        if name == "rtwo" {
            assert!(cmds.is_empty());
        } else {
            assert_eq!(cmds, want_cmds);
        }
    }

    assert_eq!(text, output(&["targets", "--json"]));
    let table = output(&["targets"]);
    for row in parse_json(&text).at("targets").as_arr() {
        let line = table
            .lines()
            .find(|l| l.starts_with(row.at("name").as_str()))
            .unwrap();
        assert!(line.contains(row.at("family").as_str()));
    }
}

#[test]
fn advertised_names_match_cost_models_and_direct_netlists() {
    let dir = TempDir::new("targets");
    let file = dir.write("sample.rc", "x y\nprocedure main\n x ^= y\n");
    let path = file.to_str().unwrap();
    let doc = parse_json(&output(&["targets", "--json"]));
    let mut selectors = Vec::new();
    for row in doc.at("targets").as_arr() {
        let name = row.at("name").as_str();
        let commands = row.at("commands").strs();
        for selector in std::iter::once(name).chain(row.at("aliases").strs()) {
            let cost = ["cost", path, "--target-arch", selector, "--json"];
            let netlist = ["netlist", path, "--target-arch", selector, "--width", "2"];
            let expected = if commands.contains(&"netlist") {
                Exit::Ok
            } else {
                Exit::Usage
            };
            let result = recant(&netlist);
            assert_eq!(result.code, expected, "{selector}: {result:?}");
            if commands.is_empty() {
                assert_eq!(recant(&cost).code, Exit::Usage);
                continue;
            }
            selectors.push(selector);
            let report = parse_json(&output(&cost));
            let projections = report.at("main").at("projections").as_arr();
            assert_eq!(projections.len(), 1);
            assert_eq!(projections[0].at("arch"), row.at("model"));
            for cmd in ["run", "cgen", "build", "netlist"] {
                let args = [cmd, path, "--opt", "--target-arch", selector];
                let result = recant(&args);
                assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
            }
        }
    }
    for cmd in ["run", "cgen", "build", "netlist"] {
        assert_eq!(selectors, flag_values(cmd, "--target-arch"));
    }
    selectors.push("all");
    assert_eq!(selectors, flag_values("cost", "--target-arch"));
}

#[test]
fn extra_arguments_and_unknown_flags_are_usage_errors() {
    for args in [
        &["targets", "file.rc"][..],
        &["targets", "--json", "file.rc"],
        &["targets", "--json", "--json"],
        &["targets", "--json=true"],
        &["targets", "--unknown"],
        &["targets", "--help", "--json"],
        &["targets", "--json", "--help"],
        &["targets", "--"],
        &["targets", "--", "pisa"],
    ] {
        let r = recant(args);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{args:?}: {r:?}"
        );
        assert!(r.err.starts_with("recant: `targets` takes "));
        assert!(r.err.ends_with(&format!(" {HINT}\n")));
        assert_eq!(r.err.lines().count(), 1);
    }
}

#[test]
fn discovery_help_and_manual_describe_the_listing() {
    let help = output(&["--help"]);
    for cmd in ["editions", "targets"] {
        for flag in ["-h", "--help"] {
            assert_eq!(output(&[cmd, flag]), help);
        }
    }
    let man = output(&["man", "recant"]).replace("\\-", "-");
    assert!(man.contains("\n.B targets\n"));
    for reference in [help, man] {
        for term in [
            "recant targets [--json]",
            "recant.targets.v1",
            "RTWO",
            "--target-arch",
        ] {
            assert!(reference.contains(term), "{term}");
        }
    }
}
