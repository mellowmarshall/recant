use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

fn python(output: &str, script: &str) {
    let mut child = Command::new("python3")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(output.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\ninput: {output}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn json(output: &str, checks: &str) {
    python(
        output,
        &format!("import json,sys\nd=json.loads(sys.stdin.read())\n{checks}"),
    );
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
        json(
            &output.out,
            &format!(
                "assert d['passed'] and d['opt'] and d['replay'] is None\nassert d['engine']=={engine:?}\nassert d['checked']==d['iterations']==8 and d['failure'] is None"
            ),
        );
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
    for engine in ["mir", "emu", "both"] {
        for opt in [false, true] {
            let mut flags = vec!["--replay", "0x6,4294967295", "--engine", engine, "--json"];
            if opt {
                flags.push("--opt");
            }
            let ok = run(path, &flags);
            assert_eq!(ok.code, Exit::Ok, "{ok:?}");
            json(
                &ok.out,
                "assert d['passed'] and d['replay']==[6,4294967295]\nassert d['checked']==d['iterations']==1 and d['skipped_requires']==0",
            );
            flags[1] = "8,3";
            let fail = run(path, &flags);
            assert_eq!(fail.code, Exit::Diagnostics, "{fail:?}");
            json(
                &fail.out,
                "assert not d['passed'] and d['replay']==[8,3]\nassert d['failure']['property']=='ensures'\nassert d['failure']['shrunk_input']==[8,3]\nassert '--replay 8,3' in d['failure']['detail']",
            );
            flags[1] = "10,0";
            let fail = run(path, &flags);
            assert_eq!(fail.code, Exit::Diagnostics, "{fail:?}");
            json(
                &fail.out,
                "assert d['failure']['property']=='requires' and d['checked']==1",
            );
        }
    }
    let human = run(path, &["--replay", "6,0"]);
    assert_eq!(human.code, Exit::Ok, "{human:?}");
    assert!(human.out.starts_with("PASS"));
    let human = run(path, &["--opt", "--replay", "8,0"]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(human.out.contains("ensures:") && human.out.contains("--replay 8,0"));
    for value in [
        "",
        "1",
        "1,2,3",
        "1,",
        ",1",
        "1,,2",
        "-1,0",
        "4294967296,0",
        "0x,0",
        "bad,0",
        "[1,2]",
    ] {
        let output = run(path, &["--opt", "--replay", value]);
        assert_eq!(output.code, Exit::Usage, "{value}: {output:?}");
        assert!(output.err.contains("--replay") && output.out.is_empty());
    }
    let duplicate = run(path, &["--replay", "0,0", "--replay", "0,0"]);
    assert_eq!(duplicate.code, Exit::Usage, "{duplicate:?}");
    let missing = run(path, &["--replay"]);
    assert_eq!(missing.code, Exit::Usage, "{missing:?}");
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
        json(
            &output.out,
            "assert d['passed'] and d['opt'] and d['checked']==1",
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
    json(&output.out, "assert d['failure']['property']=='entry_zero'");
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
        python(
            &output.out,
            r#"import re,sys
s=sys.stdin.read()
tokens=re.findall(r'"(?:\\.|[^"\\])*"|[{}]|[^"{}]+',s)
assert ''.join(tokens)==s
level=0
for t in tokens:
 if t=='{': level+=1
 if t=='}': level-=1
 assert level>=0
assert level==0
nodes=set(re.findall(r'^\s+(\w+) \[label=',s,re.M))
for a,b in re.findall(r'(\w+) -> (\w+) \[',s):
 assert a in nodes and b in nodes
assert '\\n' in s
"#,
        );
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
    json(
        &output.out,
        r#"assert d['vars']==['a','b'] and d['memory']==0
assert d['main']['name']=='main' and [p['name'] for p in d['procs']]==['bump']
s=d['summary']
assert s==dict(procs=2,blocks=5,instructions=5,updates=1,swaps=2,mem=0,calls=2,burns=0,parks=0),s
ps=[d['main']]+d['procs']
assert sum(len(p['blocks']) for p in ps)==s['blocks']
assert sum(len(b['instrs']) for p in ps for b in p['blocks'])==s['instructions']
for p in ps:
 assert [b['id'] for b in p['blocks']]==list(range(len(p['blocks'])))
 for b in p['blocks']:
  assert isinstance(b['head'],str) and isinstance(b['tail'],str) and isinstance(b['instrs'],list)
"#,
    );
    let path = examples_dir().join("linear_layer.rc");
    let path = path.to_str().unwrap();
    let plain = recant(&["mir", path, "--json"]);
    let opt = recant_tools(&["mir", path, "--opt", "--json"], &no_tools());
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    python(
        &format!("[{},{}]", plain.out, opt.out),
        "import json,sys\na,b=json.load(sys.stdin)\nassert a['vars']==b['vars']\nassert a['summary']['instructions']>b['summary']['instructions']\nassert a['procs']!=b['procs']",
    );
    let file = Temp::with(
        "mir-memory.rc",
        "array data[3]\na\nprocedure main\n a ^= data[1]; park a; wake a; burn a",
    );
    let output = recant(&["mir", file.path().to_str().unwrap(), "--json"]);
    assert_eq!(output.code, Exit::Ok, "{output:?}");
    json(
        &output.out,
        "assert d['memory']==3\nassert d['summary']['mem']==1 and d['summary']['parks']==2 and d['summary']['burns']==1",
    );
}

#[test]
fn fuzz_mir_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(help.out.contains("[--dot | --json]") && help.out.contains("--replay W,W,..."));
    for shell in ["bash", "zsh", "fish"] {
        let output = recant(&["completions", shell]);
        assert_eq!(output.code, Exit::Ok, "{output:?}");
        for word in ["dot", "replay", "opt"] {
            assert!(output.out.contains(word), "{shell}: {word}");
        }
    }
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(man.out.contains("Graphviz") && man.out.contains("comma\\-separated fuzz store"));
}
