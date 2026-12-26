#![doc = "Subprocess contracts for architecture discovery and selector parity."]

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
    let text = json(
        &["targets"],
        Exit::Ok,
        r#"
assert list(d) == ['schema', 'default_target', 'targets']
assert d['schema'] == 'recant.targets.v1' and d['default_target'] == 'pisa'
rows = d['targets']
assert [r['name'] for r in rows] == ['pisa', '2lal', 's2lal', 'rtwo', 'optical', 'native']
assert [r['aliases'] for r in rows] == [['pisa-t'], ['adiabatic-2lal'], ['adiabatic-s2lal'], [], ['optical-mzi'], ['native-host']]
assert [r['model'] for r in rows] == ['pisa-t', 'adiabatic-2lal', 'adiabatic-2lal', None, 'optical-mzi', 'native-host']
assert [r['phase_count'] for r in rows] == [None, 4, 8, 8, 0, None]
for r in rows:
    assert list(r) == ['name','aliases','model','phase_count','family','optical','adiabatic','commands','provenance']
    assert r['phase_count'] is None or type(r['phase_count']) is int
    assert r['optical'] is (r['name'] == 'optical')
    assert r['adiabatic'] is (r['name'] in ('2lal','s2lal','rtwo'))
    assert r['provenance'] == ('[A]' if r['phase_count'] is None else '[I] UNCALIBRATED')
    commands = ['cost','opt','run','build','cgen']
    if r['name'] in ('2lal','s2lal','optical'):
        commands.insert(2, 'netlist')
    assert r['commands'] == ([] if r['name'] == 'rtwo' else commands)
"#,
    );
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
