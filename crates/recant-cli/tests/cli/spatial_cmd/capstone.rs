use super::{file, json, ok, refusal};
use crate::cli_json::{Json, parse};
use crate::stdin_cache_guards::{CLEAN_2027, Tree};
use crate::support::wait_bounded;
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const PIPE: &str = "pipeline_2stage";
const RESIDENT: &str = "1,2,0,0,0,2,2,44,45,0,0";
const TAG: &str = "[I] UNCALIBRATED";

#[track_caller]
fn tool(dir: &Path, program: &str, args: &[&str]) -> String {
    let child = Command::new(program)
        .current_dir(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let result = wait_bounded(child, Duration::from_secs(20)).unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{program}: {result:?}"
    );
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn retime_checks_minimum_budget_and_inverse_matrix() {
    let path = file(PIPE);
    let text = ok(&["spatial", "retime", &path]);
    assert!(text.contains("minimum 1  budget 1  allocated 1"));
    assert!(text.contains("roundtrip verified"));
    let md = ok(&["spatial", "retime", &path, "--markdown"]);
    assert!(md.starts_with("# Spatial retiming"));
    assert!(md.contains("| samples | 4 | 1 | 1 |"));
    let base = json(&["retime", &path]);
    assert_eq!(base.at("schema").as_str(), "recant.cli.spatial.retime.v1");
    assert_eq!(base.at("provenance").as_str(), TAG);
    assert_eq!(base.at("budget").as_i64(), 1);
    assert_eq!(base.at("channels")[0].at("before").as_i64(), 4);
    assert_eq!(base.at("forward_policies").as_i64(), 4);
    assert_eq!(base.at("backward_pairs").as_i64(), 16);
    assert_eq!(base.at("refused_pairs").as_i64(), 0);
    assert!(base.at("roundtrip").as_bool());
    let args = ["retime", &path, "--store", RESIDENT, "--budget", "3"];
    let sized = json(&args);
    assert_eq!(sized, json(&args));
    assert_eq!(sized.at("budget").as_i64(), 3);
    assert_eq!(sized.at("minimum_words").as_i64(), 2);
    assert_eq!(sized.at("allocated_words").as_i64(), 2);
    assert_eq!(sized.at("channels")[0].at("after").as_i64(), 2);
    assert_eq!(sized.at("after").at("makespan_ps").as_i64(), 400);
    assert_ne!(sized.at("before"), base.at("before"));
    let multi = json(&["retime", &file("hetero_links")]);
    assert_eq!(multi.at("minimum_words").as_i64(), 4);
    assert_eq!(multi.at("channels").as_arr().len(), 4);
    let horizon = json(&["retime", &file("commit_horizon")]);
    assert!(!horizon.at("roundtrip").as_bool());
    assert_eq!(horizon.at("committed_words").as_i64(), 1);
    assert_eq!(horizon.at("backward_pairs").as_i64(), 0);
    assert_eq!(horizon.at("refused_pairs").as_i64(), 16);
}

#[test]
fn retime_default_matches_the_exact_minimum_in_every_format() {
    for name in super::PROGRAMS {
        let path = file(name);
        let minimum = json(&["retime", &path])
            .at("minimum_words")
            .as_i64()
            .to_string();
        for format in [&[][..], &["--json"], &["--markdown"]] {
            let mut args = vec!["spatial", "retime", &path];
            args.extend_from_slice(format);
            let default = ok(&args);
            args.extend(["--budget", &minimum]);
            assert_eq!(default, ok(&args), "{args:?}");
        }
    }
}

#[test]
fn retime_spends_an_extra_word_to_remove_backpressure() {
    let tree = Tree::new("spatial-retime");
    let src = fs::read_to_string(file(PIPE))
        .unwrap()
        .replace("Producer at 2lal", "Producer at optical")
        .replace("Consumer at optical", "Consumer at 2lal");
    let base = parse(&tree.ok("spatial retime - --json", &src));
    let extra = parse(&tree.ok("spatial retime - --json --budget 2", &src));
    assert_eq!(base.at("allocated_words").as_i64(), 1);
    assert_eq!(base.at("after").at("send_stalls").as_i64(), 4);
    assert_eq!(extra.at("allocated_words").as_i64(), 2);
    assert_eq!(extra.at("after").at("send_stalls").as_i64(), 0);
    assert_eq!(extra.at("before"), base.at("before"));
    assert!(extra.at("roundtrip").as_bool());
}

#[test]
fn retime_rejects_shortfalls_and_invalid_stores() {
    let path = file(PIPE);
    refusal(
        &["retime", &path, "--budget", "0"],
        Exit::Stop,
        "budget shortfall",
    );
    refusal(
        &[
            "retime", &path, "--budget", "1", "--store", RESIDENT, "--json",
        ],
        Exit::Stop,
        "minimum 2, available 1",
    );
    refusal(
        &["retime", &path, "--store", "1,2"],
        Exit::Usage,
        "expected 11 words",
    );
    refusal(
        &["retime", &path, "--store", "1,2,3,0,0,0,0,0,0,0,0"],
        Exit::Stop,
        "NonZeroTarget",
    );
}

#[test]
fn reject_missing_conflicting_and_unrelated_arguments() {
    let path = file(PIPE);
    let p = path.as_str();
    for args in [
        &["abi", p][..],
        &["netlist", p],
        &["abi", "--out", "pkg"],
        &["netlist", p, "--out", "dir", "--markdown"],
        &["retime"],
        &["retime", p, "--budget", "-1"],
        &["retime", p, "--budget", "foo"],
        &["retime", p, "--budget", "1", "--budget", "2"],
        &["retime", p, "--json", "--markdown"],
        &["retime", p, "--roundtrip"],
        &["run", p, "--budget", "2"],
        &["signoff", p],
        &["signoff", "--pipeline", "fft8_q15"],
        &["signoff", "--json", "--markdown"],
        &["signoff", "--fabric", "unknown"],
    ] {
        refusal(args, Exit::Usage, "recant:");
    }
}

#[test]
fn abi_runs_the_emitted_python_binding_in_both_directions() {
    let tree = Tree::new("spatial-abi");
    let dir = tree.p("nested/bindings");
    let path = dir.to_str().unwrap();
    let meta = json(&["abi", &file(PIPE), "--out", path]);
    assert_eq!(meta.at("schema").as_str(), "recant.cli.spatial.abi.v1");
    assert_eq!(meta.at("prefix").as_str(), PIPE);
    assert_eq!(meta.at("out").as_str(), path);
    assert_eq!(meta.at("abi_version").as_i64(), 1);
    assert_eq!(meta.at("register_count").as_i64(), 4);
    assert_eq!(meta.at("queue_capacity").as_i64(), 4);
    assert_eq!(meta.at("receipt_count").as_i64(), 0);
    assert_eq!(meta.at("files").as_arr().len(), 4);
    for (i, ext) in ["h", "c", "hpp", "py"].iter().enumerate() {
        let name = format!("{PIPE}.{ext}");
        assert_eq!(meta.at("files")[i].as_str(), name);
        assert!(fs::metadata(dir.join(name)).unwrap().len() > 0);
    }
    assert!(
        tree.read("nested/bindings/pipeline_2stage.hpp")
            .contains("namespace pipeline_2stage_cpp")
    );
    tool(
        &dir,
        "cc",
        &[
            "-shared",
            "-fPIC",
            "-O2",
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pthread",
            "pipeline_2stage.c",
            "-o",
            "libpipeline_2stage.so",
        ],
    );
    if Command::new("c++").arg("--version").output().is_ok() {
        tool(
            &dir,
            "c++",
            &[
                "-std=c++20",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-fsyntax-only",
                "-x",
                "c++",
                "pipeline_2stage.hpp",
            ],
        );
    }
    let python = r#"import pipeline_2stage as pipe
start = [17, 4294967295, 0, 0]
forward = pipe.run_forward(start)
assert forward.registers == [0, 0, 17, 4294967295]
assert forward.telemetry.forward_transfers == 2
back = pipe.run_backward(forward.registers, forward.queues, forward.lengths)
assert back.registers == start
assert back.queues == [0] * 4 and back.lengths == [0]
assert back.telemetry.backward_transfers == 2
assert pipe.run_roundtrip(start).registers == start
print("restored")
"#;
    assert_eq!(tool(&dir, "python3", &["-B", "-c", python]), "restored\n");
}

#[test]
fn netlist_lints_the_emitted_cluster_and_runs_its_testbench() {
    let tree = Tree::new("spatial-netlist");
    let dir = &tree.0;
    let meta = json(&["netlist", &file(PIPE), "--out", dir.to_str().unwrap()]);
    assert_eq!(meta.at("schema").as_str(), "recant.cli.spatial.netlist.v1");
    assert_eq!(
        meta.at("module").as_str(),
        "recant_spatial_cluster_pipeline_2stage"
    );
    assert_eq!(meta.at("files").as_arr().len(), 3);
    assert!(meta.at("lint").at("verilog").as_bool());
    assert!(meta.at("lint").at("spice").as_bool());
    let report = meta.at("report");
    assert_eq!(meta.at("gates"), report.at("total").at("gates"));
    assert_eq!(meta.at("gates").as_i64(), 768);
    assert_eq!(meta.at("bridges").as_i64(), 1);
    assert_eq!(report.at("components")[2].at("link").as_str(), "wdm");
    assert_eq!(report.at("provenance").as_str(), TAG);
    let rtl = tree.read("pipeline_2stage.v");
    let tb = tree.read("pipeline_2stage_tb.v");
    let deck = tree.read("pipeline_2stage.sp");
    assert!(rtl.contains("module recant_spatial_cluster_pipeline_2stage("));
    assert!(tb.contains("module cluster_tb;") && tb.contains("dut.fifo_c0.slot_c[0]"));
    assert!(deck.contains(".subckt recant_spatial_cluster_pipeline_2stage "));
    assert!(deck.ends_with(".ends recant_spatial_cluster_pipeline_2stage\n"));
    let src = fs::read_to_string(file(PIPE)).unwrap();
    let graph = recant_syntax::spatial::parse(&src).unwrap();
    let ast = recant_syntax::contracts::parse(&src).unwrap();
    let declarations = recant_mir::spatial_declarations!(ast, graph);
    let net = recant_mir::spatial_ast::lower_program(&ast.program, &declarations).unwrap();
    let cluster = recant_netlist::spatial_cluster::compile(PIPE, &net.program).unwrap();
    cluster.lint_verilog(&rtl).unwrap();
    cluster.lint_spice(&deck).unwrap();
    if Command::new("iverilog").arg("-V").output().is_ok() {
        tool(
            dir,
            "iverilog",
            &[
                "-g2001",
                "-Wall",
                "-s",
                "cluster_tb",
                "-o",
                "sim",
                "pipeline_2stage.v",
                "pipeline_2stage_tb.v",
            ],
        );
        assert!(tool(dir, "vvp", &["sim"]).starts_with("PASS\n"));
    }
}

#[test]
fn netlist_refuses_expansion_past_the_wire_limit() {
    let tree = Tree::new("spatial-wire-limit");
    let dir = tree.p("oversized");
    refusal(
        &[
            "netlist",
            &file("fft_islands"),
            "--out",
            dir.to_str().unwrap(),
            "--json",
        ],
        Exit::Limit,
        "500000-wire limit",
    );
    assert!(!dir.exists());
}

#[test]
fn packages_accept_stdin_and_protect_existing_files() {
    let tree = Tree::new("spatial-package");
    let src = fs::read_to_string(file(PIPE)).unwrap();
    tree.run(
        "spatial netlist - --out missing",
        &src.replace("u32, 4", "u32, 17"),
    )
    .says(Exit::Compile, "recant: spatial cluster Bridge");
    assert!(!tree.p("missing").exists());
    tree.w("invalid-name.rc", &src);
    tree.w("module.rc", &src);
    tree.w("file", "keep");
    for (action, first, last) in [("abi", "h", "py"), ("netlist", "v", "sp")] {
        let args = format!("spatial {action} - --out {action}");
        let text = tree.ok(&args, &src);
        assert!(text.contains(&format!("spatial.{first}")));
        assert!(tree.p(&format!("{action}/spatial.{last}")).is_file());
        for name in ["invalid-name", "module"] {
            tree.go(&format!("spatial {action} {name}.rc --out missing"))
                .says(Exit::Usage, "recant:");
        }
        tree.run(&format!("spatial {action} - --out missing"), CLEAN_2027)
            .says(Exit::Diagnostics, "-:");
        tree.run(&format!("spatial {action} - --out missing/../pkg"), &src)
            .says(Exit::Usage, "recant:");
        assert!(!tree.p("missing").exists());
        tree.run(&format!("spatial {action} - --out file"), &src)
            .says(Exit::Io, "recant:");
        tree.w(&format!("collision/spatial.{last}"), "keep");
        tree.run(&format!("spatial {action} - --out collision"), &src)
            .says(Exit::Io, "recant:");
        assert!(!tree.p(&format!("collision/spatial.{first}")).exists());
        assert_eq!(tree.read(&format!("collision/spatial.{last}")), "keep");
    }
    assert_eq!(tree.read("file"), "keep");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(tree.p("abi"), tree.p("link")).unwrap();
        tree.run("spatial abi - --out link/escaped", &src)
            .says(Exit::Io, "recant:");
        assert!(!tree.p("abi/escaped").exists());
    }
}

fn signoff(args: &[&str]) -> String {
    let command = [&["spatial", "signoff"][..], args].concat();
    let text = ok(&command);
    assert!(text.contains(TAG));
    text
}

fn strict_json(text: &str) -> Json {
    let tree = Tree::new("spatial-report");
    tree.w("report.json", text);
    let python = r#"import json
def reject(value):
    raise ValueError(value)
with open("report.json", encoding="utf-8") as f:
    json.load(f, parse_constant=reject)
"#;
    tool(&tree.0, "python3", &["-c", python]);
    parse(text)
}

#[test]
fn signoff_projects_each_fabric_and_repeats_exactly() {
    let text = signoff(&["--json"]);
    assert_eq!(text, signoff(&["--json"]));
    let report = strict_json(&text);
    assert_eq!(
        report.at("schema").as_str(),
        "recant.cli.spatial.signoff.v1"
    );
    assert_eq!(report.at("provenance").as_str(), TAG);
    assert_eq!(report.at("mission_years").as_f64(), 10.0);
    let rows = report.at("fabrics").as_arr();
    assert_eq!(rows.len(), 4);
    let expected = [
        ("wire", "wire", 0, 26.83),
        ("hybrid_bond", "hybrid_bond_3d", 8, 28.83),
        ("serdes", "interposer_2_5d", 20, 29.31),
        ("wdm", "wdm", 20, 34.58),
    ];
    for (row, (name, model, passed, peak)) in rows.iter().zip(expected) {
        assert_eq!(row.at("fabric").as_str(), name);
        let thermal = row.at("thermal");
        assert_eq!(thermal.at("cases").as_i64(), 20);
        assert_eq!(thermal.at("passed").as_i64(), passed);
        assert!((thermal.at("peak_temp_c").as_f64() - peak).abs() < 0.01);
        let aging = row.at("reliability");
        assert!(aging.at("r_on_ratio").as_f64() > 1.0);
        assert!(aging.at("leakage_ratio").as_f64() < 1.0);
        let x = row.at("crossover");
        assert_eq!(x.at("model").as_str(), model);
        let comparisons = x.at("workloads").as_arr();
        assert_eq!(comparisons.len(), 5);
        assert_eq!(comparisons[0].at("workload").as_str(), "fft8_q15");
        assert!(comparisons[0].at("energy_ratio").as_f64() > 1.0);
    }
    let args = ["--fabric", "wdm", "--json"];
    let single = signoff(&args);
    assert_eq!(single, signoff(&args));
    let wdm = strict_json(&single);
    assert_eq!(wdm.at("fabrics").as_arr(), &rows[3..]);
    let shift = rows[3].at("reliability").at("delta_vth_v").as_f64();
    assert!((shift - 0.031399).abs() < 1e-6);
    let fft = &rows[3].at("crossover").at("workloads")[0];
    assert!((fft.at("f_breakeven_mhz").as_f64() - 44.09749).abs() < 1e-4);
}

#[test]
fn signoff_text_and_markdown_preserve_the_selected_fabrics() {
    let text = signoff(&[]);
    assert!(text.starts_with("Spatial signoff"));
    for link in ["wire", "hybrid_bond", "serdes", "wdm"] {
        assert!(text.contains(&format!("\n{link}\n")));
    }
    let all = signoff(&["--markdown"]);
    assert_eq!(all.matches("## ").count(), 4);
    let args = ["--fabric", "wdm", "--markdown"];
    let md = signoff(&args);
    assert_eq!(md, signoff(&args));
    assert!(md.starts_with("# Spatial signoff"));
    assert!(md.contains("## wdm") && !md.contains("## wire"));
    assert!(md.contains("| fft8_q15 |"));
    assert!(md.contains("Thermal passes 20/20"));
}

#[test]
fn retime_stops_at_the_exact_search_limit() {
    use std::fmt::Write;
    let mut src = String::from("edition \"2028\"\n");
    for (from, to) in [("A", "B"), ("B", "A")] {
        writeln!(src, "region {from} {{ x: u32\n y: u32").unwrap();
        for n in 0..16 {
            writeln!(
                src,
                "fn put{n}() {{ send c{from}{n}, x\n send c{from}{n}, y }}"
            )
            .unwrap();
            writeln!(
                src,
                "fn take{n}() {{ recv c{to}{n}, x\n recv c{to}{n}, y }}"
            )
            .unwrap();
        }
        src.push_str("}\n");
        for n in 0..16 {
            writeln!(
                src,
                "channel c{from}{n}: Stream<u32, 2> from {from} to {to}"
            )
            .unwrap();
        }
    }
    src.push_str("fn main() {\n");
    for n in 0..16 {
        for op in ["put", "take"] {
            writeln!(src, "cant A::{op}{n}()\ncant B::{op}{n}()").unwrap();
        }
    }
    src.push_str("}\n");
    let tree = Tree::new("spatial-bursts");
    tree.ok("spatial mir -", &src);
    tree.run("spatial retime - --json", &src)
        .says(Exit::Limit, "recant: exact FIFO search exceeded the limit");
}
