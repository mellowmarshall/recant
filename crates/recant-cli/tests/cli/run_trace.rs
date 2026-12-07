use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn json(out: &[&str], checks: &str) {
    let code = format!(
        "import json,sys\nr = [json.loads(s) for s in sys.stdin.read().split('\\x1e')]\nj = r[0]\n{checks}\n"
    );
    let mut child = Command::new("python3")
        .args(["-c", &code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(out.join("\x1e").as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{out:?}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn run_trace_reverses_deltas_and_maps_backward_indices() {
    let file = Temp::with(
        "trace-reverse.rc",
        "x a\nprocedure main\n  x += 2;\n  x <=> m[a];\n  park x;\n  wake x\n",
    );
    let path = file.path().to_str().unwrap();
    let f = recant(&["run", path, "--trace", "--json", "--store", "3,0 m 9"]);
    let b = recant(&[
        "run",
        path,
        "--trace",
        "--json",
        "--backward",
        "--store",
        "9,0 m 5",
    ]);
    assert_eq!((f.code, b.code), (Exit::Ok, Exit::Ok), "{f:?} {b:?}");
    json(
        &[&f.out, &b.out],
        r#"
f,b = r
assert f['vars'] == {'x':9,'a':0} and f['memory'] == [5]
assert b['vars'] == {'x':3,'a':0} and b['memory'] == [9]
assert f['steps'] == b['steps'] == 5
assert not f['truncated'] and not b['truncated']
fe = [e for e in f['events'] if e['deltas']]
be = [e for e in b['events'] if e['deltas']][::-1]
assert len(fe) == len(be) == 4
for a,z in zip(fe,be):
 assert (a['line'],a['col'],a['site']) == (z['line'],z['col'],z['site'])
 assert a['dir'] == 'forward' and z['dir'] == 'backward'
 assert [(d['target'],d['before'],d['after']) for d in a['deltas']] == [(d['target'],d['after'],d['before']) for d in z['deltas']]
assert [(e['line'],e['col']) for e in fe] == [(3,3),(4,3),(5,3),(6,3)]
assert any(d['target']=='m[0]' for e in fe for d in e['deltas'])
assert any(d['target']=='park(x)' for e in fe for d in e['deltas'])
"#,
    );
    let human = recant(&["run", path, "--trace", "--store", "3,0 m 9"]);
    assert_eq!(human.code, Exit::Ok);
    for expected in [
        "main forward depth=0 3:3",
        "x: 3 -> 5",
        "m[0]: 9 -> 5",
        "[9, 0, 5]",
    ] {
        assert!(human.out.contains(expected), "{human:?}");
    }
}

#[test]
fn run_trace_nested_cant_recant_and_ed2027_memory_locations() {
    let src = "edition \"2027\"\nstruct Point { x: u32 }\np: Point\na: [u32; 2]\nfn leaf(v: &mut u32) {\n  v += 3\n}\nfn outer(v: &mut u32) {\n  cant leaf(v)\n}\nfn main() {\n  cant outer(&mut p.x)\n  a[0] += p.x\n  recant outer(&mut p.x)\n}\n";
    let file = Temp::with("trace-modern.rc", src);
    let path = file.path().to_str().unwrap();
    let r = recant(&["run", path, "--trace", "--json", "--store", "0,0 m 0,0"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &[&r.out],
        r#"
assert j['ok'] and j['memory'] == [3,0]
assert any(e['depth']==2 and 'leaf' in e['proc'] and e['dir']=='forward' and e['line']==6 and e['col']==3 for e in j['events'])
assert any(e['depth']==2 and 'leaf' in e['proc'] and e['dir']=='backward' and e['line']==6 and e['col']==3 for e in j['events'])
assert any(e['line']==13 and e['col']==3 and any(d['target']=='m[0]' for d in e['deltas']) for e in j['events'])
assert any(e['op']=='uncall' and e['depth']==0 and e['line']==14 and e['col']==3 for e in j['events'])
"#,
    );
}

#[test]
fn run_trace_stop_backtrace_live_store_and_fuel() {
    let file = Temp::with(
        "trace-stop.rc",
        "x\nprocedure inner\n  x += 7;\n  if x then skip else skip fi 0\nprocedure outer\n  call inner\nprocedure main\n  call outer\n",
    );
    let path = file.path().to_str().unwrap();
    for flags in [
        vec!["--trace", "--json"],
        vec!["--trace", "--json", "--trace-limit", "1"],
        vec!["--json"],
    ] {
        let r = recant(&[vec!["run", path], flags].concat());
        assert_eq!(r.code, Exit::Stop, "{r:?}");
        json(
            &[&r.out],
            r#"
assert not j['ok'] and j['stop']=='SAssert'
assert j['stop_location']=={'line':4,'col':31}
assert [f['proc'] for f in j['backtrace']]==['main','outer','inner']
assert [f['depth'] for f in j['backtrace']]==[0,1,2]
assert [(f['line'],f['col']) for f in j['backtrace'][:2]]==[(8,3),(6,3)]
assert j['store_at_stop']['vars']=={'x':7} and j['vars']=={'x':7}
"#,
        );
    }
    let fuel = recant(&["run", path, "--trace", "--json", "--fuel", "2"]);
    assert_eq!(fuel.code, Exit::Stop, "{fuel:?}");
    json(
        &[&fuel.out],
        "assert j['stop']=='SFuel' and j['stop_location']=={'line':6,'col':3}\nassert [f['proc'] for f in j['backtrace']]==['main','outer']\nassert j['store_at_stop']['vars']=={'x':0}",
    );
    let human = recant(&["run", path, "--trace"]);
    assert_eq!(human.code, Exit::Stop);
    for expected in [
        "stop SAssert at 4:31",
        "backtrace:",
        "main forward depth=0 8:3",
        "inner forward depth=2 4:31",
        "store_at_stop [7]",
    ] {
        assert!(human.out.contains(expected), "{human:?}");
    }
}

#[test]
fn run_trace_array_oob_division_and_backward_horizon() {
    let cases = [
        (
            "edition \"2027\"\na: [u32; 2]\ni: u32\nx: u32\nfn main() {\n  x += a[i]\n}\n",
            vec!["--store", "2,5,0 m 8,9"],
            "SAssert",
            6,
        ),
        (
            "x y\nprocedure main\n  x += 4;\n  x += 3 / y\n",
            vec![],
            "SAssert",
            4,
        ),
        (
            "x\nprocedure main\n  burn x;\n  x -= 7\n",
            vec!["--backward"],
            "SHorizon",
            3,
        ),
    ];
    for (src, flags, stop, line) in cases {
        let col = if line == 6 { 8 } else { 3 };
        let file = Temp::with("trace-runtime-stop.rc", src);
        let r = recant(
            &[
                vec!["run", file.path().to_str().unwrap(), "--trace", "--json"],
                flags,
            ]
            .concat(),
        );
        assert_eq!(r.code, Exit::Stop, "{r:?}");
        json(
            &[&r.out],
            &format!(
                "assert j['stop']=='{stop}' and j['stop_location']=={{'line':{line},'col':{col}}}\nassert j['backtrace'][0]['proc']=='main'\nassert j['store_at_stop']['vars']['x']=={}",
                if line == 6 {
                    5
                } else if stop == "SHorizon" {
                    7
                } else {
                    4
                }
            ),
        );
    }
}

#[test]
fn run_trace_json_engines_truncation_optimization_and_outputs() {
    let file = Temp::with("trace-json.rc", "x\nprocedure main\n  x += 1;\n  x += 2\n");
    let path = file.path().to_str().unwrap();
    for engine in ["mir", "emu"] {
        let r = recant(&["run", path, "--json", "--engine", engine]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        json(
            &[&r.out],
            &format!(
                "assert j['ok'] and j['engine']=='{engine}' and j['vars']=={{'x':3}}\nassert j['final_store']['vars']==j['vars'] and 'events' not in j\nassert j['steps']>0"
            ),
        );
        let plain = recant(&["run", path, "--engine", engine]);
        assert_eq!((plain.code, plain.out.as_str()), (Exit::Ok, "[3]\n"));
    }
    let r = recant(&["run", path, "--trace", "--trace-limit", "1", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &[&r.out],
        "assert len(j['events'])==1 and j['truncated'] and j['steps']==3\nassert j['vars']=={'x':3}",
    );
    let opt = recant(&["run", path, "--opt", "--trace", "--json"]);
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    json(
        &[&opt.out],
        "assert j['vars']=={'x':3}\nassert all(e['line'] is None and e['col'] is None for e in j['events'])",
    );
    let io = Temp::with(
        "trace-output.rc",
        "x\nprocedure main\n in_exch x;\n out_commit x;\n x += 1 / 0\n",
    );
    for engine in ["mir", "emu"] {
        let r = recant(&[
            "run",
            io.path().to_str().unwrap(),
            "--json",
            "--engine",
            engine,
            "--input",
            "12",
        ]);
        assert_eq!(r.code, Exit::Stop, "{r:?}");
        json(
            &[&r.out],
            "assert j['stop']=='SAssert' and j['outputs']==[12]\nassert j['store_at_stop']['vars']['x']==12",
        );
    }
}

#[test]
fn run_trace_usage_help_completions_and_man() {
    let file = Temp::with("trace-usage.rc", "x\nprocedure main\n x += 1\n");
    for flags in [
        vec!["--trace", "--engine", "emu"],
        vec!["--trace-limit", "5"],
        vec!["--trace", "--trace-limit", "0"],
        vec!["--trace", "--trace-limit", "nope"],
        vec!["--trace", "--trace-limit", "-1"],
    ] {
        let r = recant(&[vec!["run", file.path().to_str().unwrap()], flags].concat());
        assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    }
    for args in [
        vec!["--help"],
        vec!["completions", "bash"],
        vec!["completions", "zsh"],
        vec!["completions", "fish"],
        vec!["man"],
    ] {
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(
            r.out.contains("trace") && r.out.replace("\\-", "-").contains("trace-limit"),
            "{r:?}"
        );
    }
}
