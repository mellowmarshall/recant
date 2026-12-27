mod capstone;

use crate::cli_json::{Json, parse};
use crate::stdin_cache_guards::{CLEAN_2027, Tree};
use crate::support::{Temp, csv, recant, root, wait_bounded};
use recant_ast::runs::{Outcome, runs_with_io};
use recant_cli::exit::Exit;
use std::fs;
use std::process::{Command, Stdio};
use std::time::Duration;

const PROGRAMS: [&str; 4] = [
    "pipeline_2stage",
    "fft_islands",
    "hetero_links",
    "commit_horizon",
];

fn file(name: &str) -> String {
    root()
        .join(format!("spec/lang/ed2028/{name}.rc"))
        .display()
        .to_string()
}

#[track_caller]
fn ok(args: &[&str]) -> String {
    let r = recant(args);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{args:?}: {r:?}");
    r.out
}

#[track_caller]
fn json(args: &[&str]) -> Json {
    parse(&ok(&[&["spatial"][..], args, &["--json"]].concat()))
}

#[track_caller]
fn refusal(args: &[&str], exit: Exit, message: &str) {
    let r = recant(&[&["spatial"][..], args].concat());
    assert_eq!((r.code, r.out.as_str()), (exit, ""), "{args:?}: {r:?}");
    assert!(r.err.contains(message), "{args:?}: {r:?}");
}

fn words(values: &Json) -> Vec<u32> {
    values
        .as_arr()
        .iter()
        .map(|v| u32::try_from(v.as_i64()).unwrap())
        .collect()
}

#[test]
fn topology_preserves_targets_links_and_gates() {
    let cases = [
        ("2lal", "samples", "u32", 4, "wdm"),
        ("s2lal", "spectrum", "q16", 2, "wdm"),
        ("native", "raw", "u32", 1, "wire"),
        ("pisa", "output", "u32", 2, "wire"),
    ];
    for (name, (arch, channel, ty, capacity, link)) in PROGRAMS.into_iter().zip(cases) {
        let path = file(name);
        let graph = json(&["check", &path]);
        assert!(graph.at("ok").as_bool());
        assert_eq!(graph.at("law").as_str(), "L13");
        assert_eq!(graph.at("edition").as_str(), "2028");
        let regions = graph.at("regions");
        assert_eq!(regions[0].at("arch").as_str(), arch);
        let ch = &graph.at("channels")[0];
        assert_eq!(ch.at("name").as_str(), channel);
        assert_eq!(ch.at("src"), regions[0].at("name"));
        assert_eq!(ch.at("dst"), regions[1].at("name"));
        assert_eq!(ch.at("element").as_str(), ty);
        assert_eq!(ch.at("capacity").as_i64(), capacity);
        assert_eq!(ch.at("link").as_str(), link);
        let gates = ch.at("commit_gates").as_arr();
        if name == "commit_horizon" {
            assert_eq!(gates, &[Json::Str("flush".into())]);
        } else {
            assert!(gates.is_empty());
        }
        let text = ok(&["spatial", "check", &path]);
        assert!(text.contains(&format!("channel {channel}: Stream<{ty}, {capacity}>")));
        assert!(text.contains(&format!("via {link}")));
    }
}

#[test]
fn mir_and_timed_runs_match_every_checked_in_vector() {
    for name in PROGRAMS {
        let path = file(name);
        let src = fs::read_to_string(&path).unwrap();
        let graph = json(&["check", &path]);
        let default = json(&["mir", &path]);
        assert_eq!(default.at("store"), json(&["run", &path]).at("store"));
        assert_eq!(
            default.at("islands").as_arr().len(),
            graph.at("regions").as_arr().len()
        );
        assert_eq!(
            default.at("channels").as_arr().len(),
            graph.at("channels").as_arr().len()
        );
        assert_eq!(default.at("schedules").as_arr().len(), 4);
        assert!(default.at("forward_steps").as_i64() > 0);
        let cases = runs_with_io(&src).unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let start = &case.run.start;
            let store = csv(start);
            let Outcome::Ok(end) = case.run.want else {
                let result = recant(&["spatial", "run", &path, "--store", &store]);
                assert!(
                    matches!(result.code, Exit::Stop | Exit::Usage),
                    "{result:?}"
                );
                assert!(result.out.is_empty() && !result.err.is_empty());
                continue;
            };
            let mir = json(&["mir", &path, "--store", &store]);
            assert_eq!(words(mir.at("store")), end);
            assert_eq!(mir.at("flat_words").as_i64(), start.len() as i64);
            assert_eq!(mir.at("roundtrip").as_bool(), !case.run.horizon);
            assert_eq!(mir.at("commit_horizon").as_bool(), case.run.horizon);
            let run = json(&["run", &path, "--store", &store]);
            assert_eq!(run.at("direction").as_str(), "forward");
            assert_eq!(words(run.at("store")), end);
            assert_eq!(words(run.at("output")), case.output);
            let timing = run.at("timing");
            assert!(timing.at("energy_pj").as_f64() > 0.0);
            assert!(timing.at("elapsed_ps").as_i64() > 0);
            assert_eq!(timing.at("internal_burn").as_i64(), 0);
            assert_eq!(
                timing.at("cycles").as_arr().len(),
                graph.at("regions").as_arr().len()
            );
            if case.run.horizon {
                assert_eq!(mir.at("backward_steps").as_i64(), 0);
                for flag in ["--reverse", "--roundtrip"] {
                    refusal(
                        &["run", &path, flag, "--store", &store],
                        Exit::Stop,
                        "commit horizon",
                    );
                }
                continue;
            }
            assert_eq!(mir.at("backward_steps"), mir.at("forward_steps"));
            let trip = json(&["run", &path, "--store", &store, "--roundtrip"]);
            assert_eq!(words(trip.at("store")), end);
            assert_eq!(words(trip.at("restored")), *start);
            assert_eq!(trip.at("timing"), timing);
            let reverse = json(&["run", &path, "--reverse", "--store", &csv(&end)]);
            assert_eq!(reverse.at("direction").as_str(), "reverse");
            assert_eq!(words(reverse.at("store")), *start);
            assert_eq!(reverse.at("timing"), trip.at("backward"));
        }
    }
}

#[test]
fn fabric_overrides_change_physical_cost_and_preserve_values() {
    let path = file("hetero_links");
    let run = json(&["run", &path]);
    let links: Vec<_> = run
        .at("channels")
        .as_arr()
        .iter()
        .map(|c| c.at("link").as_str())
        .collect();
    assert_eq!(links, ["wire", "hybrid_bond", "serdes", "wdm"]);
    for fabric in links {
        let args = ["run", &path, "--fabric", fabric];
        let change = json(&args);
        assert_eq!(change, json(&args));
        assert_eq!(change.at("store"), run.at("store"));
        assert_ne!(
            change.at("timing").at("energy_pj"),
            run.at("timing").at("energy_pj")
        );
        for channel in change.at("channels").as_arr() {
            assert_eq!(channel.at("link").as_str(), fabric);
        }
    }
}

#[test]
fn resident_fifo_wraps_and_reverses_without_losing_words() {
    let path = file("pipeline_2stage");
    let start = [17, 18, 0, 0, 3, 0, 1, 0, 0, 0, 44];
    let end = [0, 0, 44, 17, 1, 2, 1, 0, 18, 0, 0];
    let run = json(&["run", &path, "--store", &csv(&start), "--roundtrip"]);
    assert_eq!(words(run.at("store")), end);
    assert_eq!(words(run.at("restored")), start);
    let ch = &run.at("channels")[0];
    assert_eq!(words(ch.at("transfers")), [44, 17]);
    assert_eq!(words(ch.at("resident")), [18]);
    assert_eq!(
        words(json(&["run", &path, "--reverse", "--store", &csv(&end)]).at("store")),
        start
    );
}

#[test]
fn stdin_and_files_match_for_each_action() {
    let tree = Tree::new("spatial-stdin");
    let path = file("pipeline_2stage");
    let src = fs::read_to_string(&path).unwrap();
    for action in ["check", "mir", "run", "cgen", "retime"] {
        let text = ok(&["spatial", action, &path]);
        assert_eq!(tree.ok(&format!("spatial {action} -"), &src), text);
        assert_eq!(
            tree.ok(&format!("spatial {action} - --json"), &src),
            ok(&["spatial", action, &path, "--json"])
        );
    }
    tree.w("-", &src);
    assert_eq!(
        tree.go("spatial check -- -").ok(),
        ok(&["spatial", "check", &path])
    );
}

#[test]
fn all_l13_diagnostics_reach_the_caller() {
    let tree = Tree::new("spatial-errors");
    let src = fs::read_to_string(file("pipeline_2stage")).unwrap();
    let commit = fs::read_to_string(file("commit_horizon")).unwrap();
    let cases = [
        CLEAN_2027.to_owned(),
        src.replace("to Consumer", "to Missing"),
        src.replace("via wdm", "via copper"),
        src.replace("from Producer to Consumer", "from Consumer to Producer"),
        src.replace("recv samples, first", "recv samples, Producer::first"),
        src.replace("send samples, second", "send samples, first"),
        src.replace("u32, 4", "u32, 1"),
        commit.replace("needs(Horizon)", ""),
    ];
    for (i, bad) in cases.iter().enumerate() {
        let code = format!("R-SPT-{:03}", i + 1);
        let human = tree.run("spatial check -", bad);
        human.says(Exit::Diagnostics, "-:");
        assert!(human.err.contains(&code), "{}", human.err);
        for action in ["check", "mir", "run", "cgen", "retime"] {
            let result = tree.run(&format!("spatial {action} - --json"), bad);
            assert_eq!(result.code, Some(1));
            assert_eq!(result.err, "");
            let ds = parse(&result.out);
            assert_eq!(ds[0].at("code").as_str(), code);
            assert_eq!(ds[0].at("laws")[0].as_str(), "L13");
        }
    }
}

#[test]
fn invalid_requests_fail_before_execution() {
    let path = file("pipeline_2stage");
    let p = path.as_str();
    let missing = Temp::new("missing.rc");
    refusal(
        &["check", missing.path().to_str().unwrap()],
        Exit::Io,
        "missing.rc",
    );
    for args in [
        &[][..],
        &["unknown"],
        &["check"],
        &["run", p, "--bad"],
        &["check", p, p],
        &["check", p, "--json", "--json"],
        &["check", p, "--store", "0"],
        &["mir", p, "--reverse"],
        &["run", p, "--reverse", "--roundtrip"],
        &["run", p, "--fabric", "copper"],
        &["run", p, "--fabric", "--json"],
        &["run", p, "--store", "1,x"],
        &["run", p, "--store", "1,2"],
        &["run", p, "--store", "1,2,0,0,0,1,0,0,0,0,0"],
        &["run", p, "--store", "1,2,0,0,0,0,0,0,0,1,0"],
        &["bench", p],
        &["bench", "--pipeline", "typo"],
        &["bench", "--markdown", "--json"],
        &["cgen", p, "--out"],
    ] {
        refusal(args, Exit::Usage, "recant:");
    }
    let copy = Temp::with("copy.rc", &fs::read_to_string(p).unwrap());
    let name = copy.path().to_str().unwrap();
    refusal(&["cgen", name, "--out", name], Exit::Usage, "overwrite");
    assert_eq!(fs::read(name).unwrap(), fs::read(p).unwrap());
}

#[test]
fn concurrent_c11_is_deterministic_and_executes() {
    let cc = Command::new("cc").arg("--version").output();
    for name in PROGRAMS {
        let path = file(name);
        let text = ok(&["spatial", "cgen", &path]);
        assert!(text.contains("atomic_is_lock_free") && text.contains("pthread_create"));
        assert_eq!(json(&["cgen", &path]).at("source").as_str(), text);
        let out = Temp::new("actors.c");
        let dest = out.path().to_str().unwrap();
        let meta = json(&["cgen", &path, "--out", dest]);
        assert_eq!(meta.at("out").as_str(), dest);
        assert_eq!(meta.at("bytes").as_i64(), text.len() as i64);
        assert_eq!(fs::read_to_string(dest).unwrap(), text);
        if cc
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        let executable = Temp::new("actors");
        let build = Command::new("cc")
            .args([
                "-std=c11", "-Wall", "-Wextra", "-Werror", "-pthread", dest, "-o",
            ])
            .arg(executable.path())
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let mut cmd = Command::new(executable.path());
        cmd.arg("--json").arg("--input").arg("r0:37");
        if name != "commit_horizon" {
            cmd.arg("--roundtrip");
        }
        let child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let result = wait_bounded(child, Duration::from_secs(10)).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report = parse(std::str::from_utf8(&result.stdout).unwrap());
        if name == "commit_horizon" {
            assert_eq!(report.at("commits")[0].at("word").as_i64(), 37);
        } else {
            assert!(report.at("restored").as_bool());
            assert_eq!(
                report.at("backward").at("regions")[0].at("registers")[0].as_i64(),
                37
            );
        }
    }
}

#[test]
fn golden_pipelines_and_thermal_signoff() {
    let result = json(&["bench"]);
    let rows = result.at("pipelines").as_arr();
    assert_eq!(rows.len(), 5);
    let expected = [
        "fft8_q15",
        "fir_q15",
        "chacha20_arx",
        "haar_lift",
        "rev_transformer",
    ];
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.at("name").as_str(), expected[i]);
        assert_eq!(row.at("forward_parity").as_i64(), 12);
        assert_eq!(row.at("roundtrips").as_i64(), if i < 2 { 0 } else { 48 });
        assert_eq!(row.at("N_min_live").as_i64(), 1);
    }
    let thermal = result.at("thermal");
    assert_eq!(thermal.at("samples").as_i64(), 64);
    assert_eq!(thermal.at("provenance").as_str(), "[I] UNCALIBRATED");
    assert_eq!(thermal.at("topologies").as_arr().len(), 4);
    let stack = &thermal.at("topologies")[3];
    assert_eq!(stack.at("name").as_str(), "stressed_3d_near_bifurcation");
    assert!(stack.at("runaway_pct").as_f64() > 0.0);
    assert!(stack.at("yield_pct").as_f64() < 100.0);
    assert_eq!(stack.at("peak_sobol_total").as_arr().len(), 5);
    let single = json(&["bench", "--pipeline", "haar_lift"]);
    assert_eq!(single.at("thermal"), thermal);
    assert_eq!(single.at("pipelines").as_arr(), &rows[3..4]);
    let md = ok(&["spatial", "bench", "--markdown", "--pipeline", "fir_q15"]);
    assert!(md.contains("| fir_q15 | 12 | 0 | 1 |"));
    assert!(!md.contains("haar_lift"));
    assert!(md.contains("## Thermal signoff [I] UNCALIBRATED"));
}

#[test]
fn limits_and_unsupported_lowering_do_not_emit_partial_results() {
    let tree = Tree::new("spatial-limits");
    let src = fs::read_to_string(file("pipeline_2stage")).unwrap();
    let large = src.replace("u32, 4", "u32, 16777216");
    let wide = src.replace("u32", "u64");
    tree.run("spatial check -", &wide).ok();
    for action in ["mir", "run", "retime"] {
        tree.run(&format!("spatial {action} -"), &large)
            .says(Exit::Limit, "recant: spatial store exceeds");
    }
    tree.w("keep.c", "unchanged");
    tree.run("spatial cgen - --out keep.c", &wide)
        .says(Exit::Compile, "recant: Edition 2028 spatial lowering");
    assert_eq!(tree.read("keep.c"), "unchanged");
}

#[test]
fn spatial_actions_are_discoverable_and_the_agent_references_are_current() {
    let help = ok(&["spatial", "--help"]);
    let manual = ok(&["man", "recant"]).replace("\\-", "-");
    let synced = Command::new(env!("CARGO_BIN_EXE_recant-agent-docs"))
        .arg("--check")
        .current_dir(root())
        .output()
        .unwrap();
    assert!(synced.status.success(), "{synced:?}");
    let skill = fs::read_to_string(root().join("SKILL.md")).unwrap();
    let llms = fs::read_to_string(root().join("llms.txt")).unwrap();
    for action in [
        "check", "mir", "run", "cgen", "bench", "retime", "abi", "netlist", "signoff",
    ] {
        for text in [&help, &manual, &skill, &llms] {
            assert!(
                text.contains(&format!("recant spatial {action}")),
                "{action}"
            );
        }
    }
    for text in [&skill, &llms] {
        for term in [
            "edition \"2028\"",
            "Stream<T, N>",
            "needs(Horizon)",
            "R-SPT-001",
            "R-SPT-008",
        ] {
            assert!(text.contains(term), "{term}");
        }
    }
    for shell in ["bash", "zsh", "fish"] {
        let script = ok(&["completions", shell]);
        for term in [
            "spatial",
            "roundtrip",
            "hybrid_bond",
            "rev_transformer",
            "retime",
            "abi",
            "netlist",
            "signoff",
        ] {
            assert!(script.contains(term), "{shell}: {term}");
        }
    }
}

#[test]
fn spatial_completions_offer_files_only_for_file_actions() {
    let bash = Temp::with("spatial.bash", &ok(&["completions", "bash"]));
    let probe = r#"source "$1" || exit 1
for action in bench signoff retime abi netlist; do
    COMP_WORDS=(recant spatial "$action" pipeline_2)
    COMP_CWORD=3
    _recant_completions
    printf '%s=%s\n' "$action" "${COMPREPLY[*]}"
done"#;
    let result = Command::new("bash")
        .args(["--noprofile", "--norc", "-c", probe, "probe"])
        .arg(bash.path())
        .current_dir(root().join("spec/lang/ed2028"))
        .output()
        .unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "bench=\nsignoff=\nretime=pipeline_2stage.rc\nabi=pipeline_2stage.rc\nnetlist=pipeline_2stage.rc\n"
    );

    let fish = ok(&["completions", "fish"]);
    assert!(fish.contains(concat!(
        "complete -c recant -F -n '__fish_seen_subcommand_from spatial; ",
        "and __fish_seen_subcommand_from check mir run cgen retime abi netlist'"
    )));
    assert!(fish.contains("-f -n '__fish_seen_subcommand_from spatial' -a 'signoff'"));
}
