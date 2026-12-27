use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use std::collections::BTreeSet;

fn ints(j: &Json) -> Vec<i64> {
    j.as_arr().iter().map(Json::as_i64).collect()
}

fn check_dot(s: &str) {
    let mut level: i32 = 0;
    let mut in_str = false;
    let mut esc = false;
    for b in s.bytes() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'{' => level += 1,
                b'}' => {
                    level -= 1;
                    assert!(level >= 0, "unbalanced DOT braces:\n{s}");
                }
                _ => {}
            }
        }
    }
    assert!(!in_str && level == 0, "unterminated DOT:\n{s}");
    let mut nodes = BTreeSet::new();
    for line in s.lines() {
        let trimmed = line.trim_start();
        if let Some((name, _)) = trimmed.split_once(" [label=")
            && !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            nodes.insert(name);
        }
    }
    for line in s.lines() {
        let trimmed = line.trim_start();
        if let Some((edge, _)) = trimmed.split_once(" [")
            && let Some((a, b)) = edge.split_once(" -> ")
        {
            assert!(nodes.contains(a) && nodes.contains(b), "{a} -> {b}\n{s}");
        }
    }
    assert!(s.contains("\\n"), "{s}");
}

fn run(path: &str, flags: &[&str]) -> Ran {
    let mut args = vec!["fuzz", path, "--iterations", "8", "--seed", "42"];
    args.extend_from_slice(flags);
    recant_tools(&args, &no_tools())
}

#[test]
fn fuzz_opt_real_rewrites_all_engines_and_formats() {
    let path = examples_dir().join("linear_layer.rc");
    let path = path.to_str().unwrap();
    let plain = recant(&["mir", path]);
    let opt = recant_tools(&["mir", path, "--opt"], &no_tools());
    assert_eq!(plain.code, Exit::Ok, "{plain:?}");
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    assert_ne!(plain.out, opt.out);
    for engine in ["mir", "emu", "both"] {
        let human = run(path, &["--opt", "--engine", engine]);
        assert_eq!(human.code, Exit::Ok, "{human:?}");
        assert!(human.out.starts_with("PASS seed=42"), "{human:?}");
        let output = run(path, &["--opt", "--engine", engine, "--json"]);
        assert_eq!(output.code, Exit::Ok, "{output:?}");
        let d = parse(&output.out);
        assert!(d.field("passed").as_bool() && d.field("opt").as_bool());
        assert!(d.field("replay").is_null() && d.field("failure").is_null());
        assert_eq!(d.field("engine").as_str(), engine);
        assert_eq!(d.field("checked").as_i64(), 8);
        assert_eq!(d.field("iterations").as_i64(), 8);
        assert_eq!(output, run(path, &["--opt", "--engine", engine, "--json"]));
    }
}

#[test]
fn fuzz_replay_pass_failure_contracts_and_usage() {
    let file = Temp::with(
        "replay.rc",
        "a b\nprocedure main\n requires a <= 9\n ensures old(a) < 7\n a += b; a -= b\n",
    );
    let path = file.path().to_str().unwrap();
    for opt in [false, true] {
        let mut flags = vec!["--replay", "0x6,4294967295", "--engine", "both", "--json"];
        if opt {
            flags.push("--opt");
        }
        let ok = run(path, &flags);
        assert_eq!(ok.code, Exit::Ok, "{ok:?}");
        let d = parse(&ok.out);
        assert!(d.field("passed").as_bool());
        assert_eq!(ints(d.field("replay")), [6, 4_294_967_295]);
        assert_eq!(d.field("checked").as_i64(), 1);
        assert_eq!(d.field("iterations").as_i64(), 1);
        assert_eq!(d.field("skipped_requires").as_i64(), 0);

        flags[1] = "8,3";
        let fail = run(path, &flags);
        assert_eq!(fail.code, Exit::Diagnostics, "{fail:?}");
        let d = parse(&fail.out);
        assert!(!d.field("passed").as_bool());
        assert_eq!(ints(d.field("replay")), [8, 3]);
        let f = d.field("failure");
        assert_eq!(f.field("property").as_str(), "ensures");
        assert_eq!(ints(f.field("shrunk_input")), [8, 3]);
        assert!(f.field("detail").as_str().contains("--replay 8,3"));

        flags[1] = "10,0";
        let fail = run(path, &flags);
        assert_eq!(fail.code, Exit::Diagnostics, "{fail:?}");
        let d = parse(&fail.out);
        assert_eq!(d.field("failure").field("property").as_str(), "requires");
        assert_eq!(d.field("checked").as_i64(), 1);
    }
    let human = run(path, &["--replay", "6,0"]);
    assert_eq!(human.code, Exit::Ok, "{human:?}");
    assert!(human.out.starts_with("PASS"));
    let human = run(path, &["--opt", "--replay", "8,0"]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(human.out.contains("ensures:") && human.out.contains("--replay 8,0"));
    for value in ["", "1", "1,2,3", "bad,0"] {
        let output = run(path, &["--opt", "--replay", value]);
        assert_eq!(output.code, Exit::Usage, "{value}: {output:?}");
        assert!(output.err.contains("--replay") && output.out.is_empty());
    }
    assert_eq!(
        run(path, &["--replay", "0,0", "--replay", "0,0"]).code,
        Exit::Usage
    );
    assert_eq!(run(path, &["--replay"]).code, Exit::Usage);
}

#[test]
fn fuzz_opt_replay_memory_horizons_and_scoped_slots() {
    for (source, input) in [
        ("array data[2]\na\nprocedure main\na ^= data[1]", "3,5,7"),
        ("a\nprocedure main\n burn a", "9"),
        ("a\nprocedure main\n out_commit a", "9"),
        ("a b\nprocedure main\n park b; a += 1; wake b", "3,5"),
    ] {
        let file = Temp::with("replay-memory.rc", source);
        let output = run(
            file.path().to_str().unwrap(),
            &["--opt", "--replay", input, "--json"],
        );
        assert_eq!(output.code, Exit::Ok, "{source}: {output:?}");
        let d = parse(&output.out);
        assert!(
            d.field("passed").as_bool()
                && d.field("opt").as_bool()
                && d.field("checked").as_i64() == 1
        );
    }
    let file = Temp::with(
        "replay-scope.rc",
        "x\nprocedure main\n local t = 0 do x += t delocal t = 0",
    );
    let output = run(
        file.path().to_str().unwrap(),
        &["--replay", "0,1", "--json"],
    );
    assert_eq!(output.code, Exit::Diagnostics, "{output:?}");
    let d = parse(&output.out);
    assert_eq!(d.field("failure").field("property").as_str(), "entry_zero");
}

fn graph_source() -> &'static str {
    "a b\nprocedure bump\n a += b\nprocedure main\n if b == 0 then call bump else uncall bump fi b == 0;\n a <=> b; a <=> b\n"
}

#[test]
fn fuzz_mir_dot_cfg_calls_opt_and_plain_output() {
    let plain = Temp::with("mir-plain.rc", "a b\nprocedure main\n a += b");
    let output = recant(&["mir", plain.path().to_str().unwrap()]);
    assert_eq!(output.code, Exit::Ok, "{output:?}");
    assert_eq!(
        output.out,
        "vars a b\n\nproc main\nbegin(%0, %1)\n  %2 := %0 += %1\n  end(%2, %1)\n"
    );
    let file = Temp::with("mir-graph.rc", graph_source());
    let path = file.path().to_str().unwrap();
    let module = recant_mir::lower::lower(&recant_syntax::parse(graph_source()).unwrap()).unwrap();
    assert_eq!(
        recant(&["mir", path]).out,
        recant_mir::print::print(&module)
    );
    for opt in [false, true] {
        let mut args = vec!["mir", path, "--dot"];
        if opt {
            args.push("--opt");
        }
        let output = recant_tools(&args, &no_tools());
        assert_eq!(output.code, Exit::Ok, "{output:?}");
        assert!(output.out.starts_with("digraph recant_mir {\n"));
        assert!(
            output.out.contains("subgraph cluster_main")
                && output.out.contains("subgraph cluster_proc_0")
        );
        assert!(output.out.contains("style=dashed,label=\"call bump\""));
        assert!(output.out.contains("style=dashed,label=\"uncall bump\""));
        assert!(output.out.contains(" = true") && output.out.contains(" = false"));
        assert!(output.out.contains("jump L") && output.out.contains("block 0\\nbegin"));
        check_dot(&output.out);
        assert_eq!(output, recant_tools(&args, &no_tools()));
    }
    let conflict = recant(&["mir", path, "--dot", "--json"]);
    assert_eq!(conflict.code, Exit::Usage, "{conflict:?}");
    assert!(conflict.err.contains("--dot") && conflict.err.contains("--json"));
}

#[test]
fn fuzz_mir_json_structure_counts_and_opt_rewrites() {
    let file = Temp::with("mir-json.rc", graph_source());
    let path = file.path().to_str().unwrap();
    let output = recant(&["mir", path, "--json"]);
    assert_eq!(output.code, Exit::Ok, "{output:?}");
    let d = parse(&output.out);
    let vars: Vec<&str> = d.field("vars").as_arr().iter().map(Json::as_str).collect();
    assert_eq!(vars, ["a", "b"]);
    assert_eq!(d.field("memory").as_i64(), 0);
    assert_eq!(d.field("main").field("name").as_str(), "main");
    let proc_names: Vec<&str> = d
        .field("procs")
        .as_arr()
        .iter()
        .map(|p| p.field("name").as_str())
        .collect();
    assert_eq!(proc_names, ["bump"]);
    let s = d.field("summary");
    for (k, v) in [
        ("procs", 2),
        ("blocks", 5),
        ("instructions", 5),
        ("updates", 1),
        ("swaps", 2),
        ("mem", 0),
        ("calls", 2),
        ("burns", 0),
        ("parks", 0),
    ] {
        assert_eq!(s.field(k).as_i64(), v, "{k}: {s:?}");
    }
    let mut ps = vec![d.field("main")];
    ps.extend(d.field("procs").as_arr());
    let total_blocks: usize = ps.iter().map(|p| p.field("blocks").as_arr().len()).sum();
    let total_instrs: usize = ps
        .iter()
        .flat_map(|p| p.field("blocks").as_arr())
        .map(|b| b.field("instrs").as_arr().len())
        .sum();
    assert_eq!(total_blocks as i64, s.field("blocks").as_i64());
    assert_eq!(total_instrs as i64, s.field("instructions").as_i64());
    for p in ps {
        let blocks = p.field("blocks").as_arr();
        for (i, b) in blocks.iter().enumerate() {
            assert_eq!(b.field("id").as_i64(), i as i64);
            let _ = (
                b.field("head").as_str(),
                b.field("tail").as_str(),
                b.field("instrs").as_arr(),
            );
        }
    }

    let path = examples_dir().join("linear_layer.rc");
    let path = path.to_str().unwrap();
    let a = parse(&recant(&["mir", path, "--json"]).out);
    let opt = recant_tools(&["mir", path, "--opt", "--json"], &no_tools());
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    let b = parse(&opt.out);
    assert_eq!(a.field("vars"), b.field("vars"));
    assert!(
        a.field("summary").field("instructions").as_i64()
            > b.field("summary").field("instructions").as_i64()
    );
    assert_ne!(a.field("procs"), b.field("procs"));

    let file = Temp::with(
        "mir-memory.rc",
        "array data[3]\na\nprocedure main\n a ^= data[1]; park a; wake a; burn a",
    );
    let output = recant(&["mir", file.path().to_str().unwrap(), "--json"]);
    assert_eq!(output.code, Exit::Ok, "{output:?}");
    let d = parse(&output.out);
    assert_eq!(d.field("memory").as_i64(), 3);
    let s = d.field("summary");
    assert_eq!(
        (
            s.field("mem").as_i64(),
            s.field("parks").as_i64(),
            s.field("burns").as_i64(),
        ),
        (1, 2, 1)
    );
}
