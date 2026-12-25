use crate::cli_json::{self, Json};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::collections::BTreeMap;

fn parse_records(out: &[&str]) -> Vec<Json> {
    out.iter().copied().map(cli_json::parse).collect()
}

fn obj_ints(pairs: &[(&str, i64)]) -> Json {
    Json::Obj(
        pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), Json::Int(v)))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn ints(v: &Json) -> Vec<i64> {
    v.as_arr().iter().map(Json::as_i64).collect()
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
    let recs = parse_records(&[&f.out, &b.out]);
    let (fj, bj) = (&recs[0], &recs[1]);
    assert_eq!(fj.field("vars"), &obj_ints(&[("x", 9), ("a", 0)]));
    assert_eq!(ints(fj.field("memory")), [5]);
    assert_eq!(bj.field("vars"), &obj_ints(&[("x", 3), ("a", 0)]));
    assert_eq!(ints(bj.field("memory")), [9]);
    assert_eq!(fj.field("steps").as_i64(), 5);
    assert_eq!(bj.field("steps").as_i64(), 5);
    assert!(!fj.field("truncated").as_bool() && !bj.field("truncated").as_bool());
    let fe: Vec<&Json> = fj
        .field("events")
        .as_arr()
        .iter()
        .filter(|e| !e.field("deltas").as_arr().is_empty())
        .collect();
    let be: Vec<&Json> = bj
        .field("events")
        .as_arr()
        .iter()
        .filter(|e| !e.field("deltas").as_arr().is_empty())
        .rev()
        .collect();
    assert_eq!((fe.len(), be.len()), (4, 4));
    for (a, z) in fe.iter().zip(&be) {
        assert_eq!(
            (a.field("line"), a.field("col"), a.field("site")),
            (z.field("line"), z.field("col"), z.field("site"))
        );
        assert_eq!(
            (a.field("dir").as_str(), z.field("dir").as_str()),
            ("forward", "backward")
        );
        let a_deltas: Vec<(&str, &Json, &Json)> = a
            .field("deltas")
            .as_arr()
            .iter()
            .map(|d| {
                (
                    d.field("target").as_str(),
                    d.field("before"),
                    d.field("after"),
                )
            })
            .collect();
        let z_deltas: Vec<(&str, &Json, &Json)> = z
            .field("deltas")
            .as_arr()
            .iter()
            .map(|d| {
                (
                    d.field("target").as_str(),
                    d.field("after"),
                    d.field("before"),
                )
            })
            .collect();
        assert_eq!(a_deltas, z_deltas);
    }
    let coords: Vec<(i64, i64)> = fe
        .iter()
        .map(|e| (e.field("line").as_i64(), e.field("col").as_i64()))
        .collect();
    assert_eq!(coords, [(3, 3), (4, 3), (5, 3), (6, 3)]);
    assert!(fe.iter().any(|e| {
        e.field("deltas")
            .as_arr()
            .iter()
            .any(|d| d.field("target").as_str() == "m[0]")
    }));
    assert!(fe.iter().any(|e| {
        e.field("deltas")
            .as_arr()
            .iter()
            .any(|d| d.field("target").as_str() == "park(x)")
    }));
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
    let j = &parse_records(&[&r.out])[0];
    assert!(j.field("ok").as_bool() && ints(j.field("memory")) == [3, 0]);
    let events = j.field("events").as_arr();
    for dir in ["forward", "backward"] {
        assert!(events.iter().any(|e| {
            e.field("depth") == &Json::Int(2)
                && e.field("proc").as_str().contains("leaf")
                && e.field("dir").as_str() == dir
                && e.field("line") == &Json::Int(6)
                && e.field("col") == &Json::Int(3)
        }));
    }
    assert!(events.iter().any(|e| {
        e.field("line") == &Json::Int(13)
            && e.field("col") == &Json::Int(3)
            && e.field("deltas")
                .as_arr()
                .iter()
                .any(|d| d.field("target").as_str() == "m[0]")
    }));
    assert!(events.iter().any(|e| {
        e.field("op").as_str() == "uncall"
            && e.field("depth") == &Json::Int(0)
            && e.field("line") == &Json::Int(14)
            && e.field("col") == &Json::Int(3)
    }));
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
        let j = &parse_records(&[&r.out])[0];
        assert!(!j.field("ok").as_bool() && j.field("stop").as_str() == "SAssert");
        assert_eq!(
            j.field("stop_location"),
            &obj_ints(&[("line", 4), ("col", 31)])
        );
        let bt = j.field("backtrace").as_arr();
        let procs: Vec<&str> = bt.iter().map(|f| f.field("proc").as_str()).collect();
        let depths: Vec<i64> = bt.iter().map(|f| f.field("depth").as_i64()).collect();
        let head_coords: Vec<(i64, i64)> = bt[..2]
            .iter()
            .map(|f| (f.field("line").as_i64(), f.field("col").as_i64()))
            .collect();
        assert_eq!(procs, ["main", "outer", "inner"]);
        assert_eq!(depths, [0, 1, 2]);
        assert_eq!(head_coords, [(8, 3), (6, 3)]);
        let want_x = obj_ints(&[("x", 7)]);
        assert_eq!(j.field("store_at_stop").field("vars"), &want_x);
        assert_eq!(j.field("vars"), &want_x);
    }
    let fuel = recant(&["run", path, "--trace", "--json", "--fuel", "2"]);
    assert_eq!(fuel.code, Exit::Stop, "{fuel:?}");
    let fj = &parse_records(&[&fuel.out])[0];
    assert_eq!(fj.field("stop").as_str(), "SFuel");
    assert_eq!(
        fj.field("stop_location"),
        &obj_ints(&[("line", 6), ("col", 3)])
    );
    let procs: Vec<&str> = fj
        .field("backtrace")
        .as_arr()
        .iter()
        .map(|f| f.field("proc").as_str())
        .collect();
    assert_eq!(procs, ["main", "outer"]);
    assert_eq!(
        fj.field("store_at_stop").field("vars"),
        &obj_ints(&[("x", 0)])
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
        let j = &parse_records(&[&r.out])[0];
        assert_eq!(j.field("stop").as_str(), stop);
        assert_eq!(
            j.field("stop_location"),
            &obj_ints(&[("line", line), ("col", col)])
        );
        assert_eq!(
            j.field("backtrace").as_arr()[0].field("proc").as_str(),
            "main"
        );
        let want_x = if line == 6 {
            5
        } else if stop == "SHorizon" {
            7
        } else {
            4
        };
        assert_eq!(
            j.field("store_at_stop").field("vars").field("x").as_i64(),
            want_x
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
        let j = &parse_records(&[&r.out])[0];
        assert!(j.field("ok").as_bool());
        assert_eq!(j.field("engine").as_str(), engine);
        assert_eq!(j.field("vars"), &obj_ints(&[("x", 3)]));
        assert_eq!(j.field("final_store").field("vars"), j.field("vars"));
        assert!(j.get("events").is_none());
        assert!(j.field("steps").as_i64() > 0);
        let plain = recant(&["run", path, "--engine", engine]);
        assert_eq!((plain.code, plain.out.as_str()), (Exit::Ok, "[3]\n"));
    }
    let r = recant(&["run", path, "--trace", "--trace-limit", "1", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let j = &parse_records(&[&r.out])[0];
    assert_eq!(j.field("events").as_arr().len(), 1);
    assert!(j.field("truncated").as_bool());
    assert_eq!(j.field("steps").as_i64(), 3);
    assert_eq!(j.field("vars"), &obj_ints(&[("x", 3)]));
    let opt = recant(&["run", path, "--opt", "--trace", "--json"]);
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    let oj = &parse_records(&[&opt.out])[0];
    assert_eq!(oj.field("vars"), &obj_ints(&[("x", 3)]));
    assert!(
        oj.field("events")
            .as_arr()
            .iter()
            .all(|e| e.field("line").is_null() && e.field("col").is_null())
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
        let j = &parse_records(&[&r.out])[0];
        assert_eq!(j.field("stop").as_str(), "SAssert");
        assert_eq!(ints(j.field("outputs")), [12]);
        assert_eq!(
            j.field("store_at_stop").field("vars").field("x").as_i64(),
            12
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
