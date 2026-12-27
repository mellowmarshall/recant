//! `--set PATH=VALUE` on `run`, `debug`, `bench` and `profile`, and
//! `run --named` decoded output (#1392), through the real binary.

use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, recant, recant_in};
use recant_cli::exit::Exit;

const SHAPES: &str = "edition \"2027\"
struct Point { x: i32, y: i32 }
struct Inner { y: u16 }
struct Outer { a: u8, inner: Inner }
x: u32
n8: u8
s8: i8
n16: u16
s16: i16
neg: i32
flag: bool
wide: u64
swide: i64
p: Point
s: Outer
t: (u32, i64)
a: [u32; 3]
grid: [[u32; 3]; 2]
wa: [u64; 2]
ia: [i64; 2]
pts: [Point; 2]
fn main() { x += 1; a[0] += 1; grid[1][2] += 1; wa[1] += 1; pts[1].x += 1; wide += 1; t.1 += 1; p.y -= 1 }
";

const SETS: &[&str] = &[
    "x=5",
    "n8=255",
    "s8=-128",
    "n16=0xffff",
    "s16=-2",
    "neg=-42",
    "flag=true",
    "wide=0x123456789abcdef0",
    "swide=-3",
    "p.x=3",
    "p.y=-4",
    "s.a=7",
    "s.inner.y=9",
    "t.0=1",
    "t.1=-5",
    "a[2]=7",
    "grid[1][2]=5",
    "grid[0][1]=2",
    "wa[1]=0x100000002",
    "ia[0]=-9",
    "pts[1].x=9",
    "pts[0].y=-1",
];

const NAMED: &str = "x = 6
n8 = 255
s8 = -128
n16 = 65535
s16 = -2
neg = -42
flag = true
wide = 1311768467463790321
swide = -3
p = { x: 3, y: -5 }
s = { a: 7, inner: { y: 9 } }
t = (1, -4)
a = [1, 0, 7]
grid = [[0, 2, 0], [0, 0, 6]]
wa = [0, 4294967299]
ia = [-9, 0]
pts = [{ x: 0, y: -1 }, { x: 10, y: 0 }]
";

fn args<'a>(cmd: &'a str, file: &'a str, sets: &[&'a str], extra: &[&'a str]) -> Vec<&'a str> {
    let mut out = vec![cmd, file];
    for s in sets {
        out.extend(["--set", s]);
    }
    out.extend_from_slice(extra);
    out
}

fn ok(r: Ran) -> String {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

fn ints(j: &Json) -> Vec<i64> {
    j.as_arr().iter().map(Json::as_i64).collect()
}

#[test]
fn set_and_named_cover_every_scalar_type_and_shape() {
    let file = Temp::with("named-shapes.rc", SHAPES);
    let path = file.path().to_str().unwrap();
    let human = ok(recant(&args("run", path, SETS, &["--named"])));
    let (line, named) = human.split_once('\n').unwrap();
    assert!(line.starts_with("[6, 255, 4294967168, 65535, 4294967294, 4294967254, 1, "));
    assert_eq!(named, NAMED);
    let j = parse(&ok(recant(&args(
        "run",
        path,
        SETS,
        &["--named", "--json"],
    ))));
    assert!(
        j.field("ok").as_bool()
            && j.field("engine").as_str() == "mir"
            && j.get("final_store").is_some()
    );
    let n = j.field("named");
    assert_eq!(
        n.keys(),
        [
            "a", "flag", "grid", "ia", "n16", "n8", "neg", "p", "pts", "s", "s16", "s8", "swide",
            "t", "wa", "wide", "x",
        ]
    );
    assert_eq!(n.field("x").as_i64(), 6);
    assert_eq!(n.field("n8").as_i64(), 255);
    assert_eq!(n.field("s8").as_i64(), -128);
    assert_eq!(n.field("n16").as_i64(), 65535);
    assert_eq!(n.field("s16").as_i64(), -2);
    assert_eq!(n.field("neg").as_i64(), -42);
    assert!(n.field("flag").as_bool());
    assert_eq!(n.field("wide").as_i64(), 0x1234_5678_9abc_def1);
    assert_eq!(n.field("swide").as_i64(), -3);
    assert_eq!(n.field("p"), &parse(r#"{"x":3,"y":-5}"#));
    assert_eq!(n.field("s"), &parse(r#"{"a":7,"inner":{"y":9}}"#));
    assert_eq!(ints(n.field("t")), [1, -4]);
    assert_eq!(ints(n.field("a")), [1, 0, 7]);
    assert_eq!(n.field("grid"), &parse("[[0,2,0],[0,0,6]]"));
    assert_eq!(ints(n.field("wa")), [0, 0x1_0000_0003]);
    assert_eq!(ints(n.field("ia")), [-9, 0]);
    assert_eq!(n.field("pts"), &parse(r#"[{"x":0,"y":-1},{"x":10,"y":0}]"#));
    let v = j.field("vars");
    assert_eq!(v.field("wide__lo").as_i64(), 0x9abc_def1);
    assert_eq!(v.field("wide__hi").as_i64(), 0x1234_5678);
    assert_eq!(v.field("swide__lo").as_i64(), 0xffff_fffd);
    assert_eq!(v.field("swide__hi").as_i64(), 0xffff_ffff);
}

#[test]
fn named_output_agrees_across_engines_opt_and_trace() {
    let file = Temp::with("named-parity.rc", SHAPES);
    let path = file.path().to_str().unwrap();
    for extra in [
        &["--engine", "mir"][..],
        &["--engine", "emu"],
        &["--engine", "emu", "--opt"],
        &["--trace"],
    ] {
        let mut flags = vec!["--named"];
        flags.extend_from_slice(extra);
        let out = ok(recant(&args("run", path, SETS, &flags)));
        assert!(out.ends_with(NAMED), "{extra:?}\n{out}");
    }
    let j = parse(&ok(recant(&args(
        "run",
        path,
        SETS,
        &["--named", "--json", "--engine", "emu", "--opt"],
    ))));
    assert_eq!(j.field("engine").as_str(), "emu");
    assert_eq!(ints(j.field("named").field("wa")), [0, 0x1_0000_0003]);
    assert_eq!(
        j.field("named").field("pts").as_arr()[1]
            .field("x")
            .as_i64(),
        10
    );
    let j = parse(&ok(recant(&args(
        "run",
        path,
        SETS,
        &["--named", "--json", "--trace"],
    ))));
    assert!(!j.field("events").as_arr().is_empty());
    assert_eq!(j.field("named").field("grid"), &parse("[[0,2,0],[0,0,6]]"));
}

#[test]
fn repeated_sets_stops_and_empty_programs_decode_cleanly() {
    let gate = Temp::with(
        "named-gate.rc",
        "edition \"2027\"\nx: u32\ngate: u32\nfn main() { x += 1; assert gate == 0 }\n",
    );
    let path = gate.path().to_str().unwrap();
    let last = ok(recant(&args("run", path, &["x=4", "x=9"], &["--named"])));
    assert_eq!(last, "[10, 0]\nx = 10\ngate = 0\n");
    let stop = recant(&args("run", path, &["gate=1"], &["--named"]));
    assert_eq!(
        (stop.code, stop.out.as_str()),
        (Exit::Stop, "stop SAssert\n")
    );
    let stop = recant(&args("run", path, &["gate=1"], &["--named", "--json"]));
    assert_eq!(stop.code, Exit::Stop);
    let j = parse(&stop.out);
    assert!(!j.field("ok").as_bool() && j.field("named").is_null());
    let empty = Temp::with("named-empty.rc", "edition \"2027\"\nfn main() {}\n");
    let path = empty.path().to_str().unwrap();
    assert_eq!(ok(recant(&["run", path, "--named"])), "[]\n(no globals)\n");
    let j = parse(&ok(recant(&["run", path, "--named", "--json"])));
    assert!(j.field("named").as_obj().is_empty());
}

#[test]
fn ecc_std_import_round_trips_through_named_sets() {
    let project = Temp::new("named-ecc");
    let dir = project.path();
    ok(recant(&[
        "init",
        dir.to_str().unwrap(),
        "--template",
        "ecc",
    ]));
    let file = "src/main.rc";
    let forward = ok(recant_in(
        dir,
        &args("run", file, &["data=0x0b", "noise=16"], &["--named"]),
    ));
    assert!(
        forward.ends_with("data = 11\nnoise = 16\ncode = 85\nerror_pos = 5\nstatus = 1\n"),
        "{forward}"
    );
    for engine in ["mir", "emu"] {
        let back = ok(recant_in(
            dir,
            &args(
                "run",
                file,
                &["data=11", "noise=16", "code=85", "error_pos=5", "status=1"],
                &["--backward", "--named", "--engine", engine],
            ),
        ));
        assert!(
            back.ends_with("data = 11\nnoise = 16\ncode = 0\nerror_pos = 0\nstatus = 0\n"),
            "{engine}: {back}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn debug_bench_and_profile_start_from_named_sets() {
    let file = Temp::with("named-tools.rc", SHAPES);
    let path = file.path().to_str().unwrap();
    let sets = &["x=5", "grid[1][2]=5", "wide=0x100000000"];
    let debug = ok(recant(&args(
        "debug",
        path,
        sets,
        &["--commands", "status; continue; status; quit", "--json"],
    )));
    let records: Vec<&str> = debug.lines().collect();
    let r0 = parse(records[0]);
    assert_eq!(r0.field("event").as_str(), "start");
    assert_eq!(r0.field("vars").field("x").as_i64(), 5);
    assert_eq!(r0.field("vars").field("wide__hi").as_i64(), 1);
    assert!(ints(r0.field("memory")).contains(&5));
    let r3 = parse(records[3]);
    assert_eq!(r3.field("command").as_str(), "status");
    assert_eq!(r3.field("vars").field("x").as_i64(), 6);
    assert!(ints(r3.field("memory")).contains(&6));

    let j = parse(&ok(recant(&args(
        "bench",
        path,
        sets,
        &["--iterations", "2", "--warmup", "0", "--json"],
    ))));
    assert_eq!(j.field("schema").as_str(), "recant.bench.v1");
    assert!(
        j.field("results").as_arr()[0]
            .field("counts")
            .field("forward_steps")
            .as_i64()
            > 0
    );

    let j = parse(&ok(recant(&args("profile", path, sets, &["--json"]))));
    let r = j.field("levels").field("rmir");
    assert!(r.field("finished").as_bool() && r.field("outcome").as_str().starts_with("[6, "));
}

#[test]
fn malformed_or_unsound_sets_are_usage_errors() {
    let file = Temp::with("named-bad.rc", SHAPES);
    let path = file.path().to_str().unwrap();
    let cases: &[(&[&str], &str)] = &[
        (
            &["--set", "x=1", "--store", "0"],
            "cannot be combined with --store",
        ),
        (&["--set", "x"], "expected PATH=VALUE"),
        (&["--set", "nope=1"], "unknown variable `nope`"),
        (&["--set", "p.z=1"], "unknown field `z`"),
        (&["--set", "a[3]=1"], "out of bounds"),
        (&["--set", "grid[1]=1"], "2 dimension(s) but 1"),
        (&["--set", "p=1"], "select one scalar field"),
        (&["--set", "n8=256"], "out of range for u8"),
    ];
    for (flags, why) in cases {
        let mut argv = vec!["run", path];
        argv.extend_from_slice(flags);
        let r = recant(&argv);
        assert_eq!(r.code, Exit::Usage, "{flags:?}: {r:?}");
        assert!(r.err.contains(why), "{flags:?}: {}", r.err);
    }
    for cmd in ["debug", "bench", "profile"] {
        let r = recant(&[cmd, path, "--set", "x=1", "--store", "0"]);
        assert_eq!(r.code, Exit::Usage, "{cmd}: {r:?}");
        assert!(
            r.err.contains("--set cannot be combined with --store"),
            "{cmd}: {}",
            r.err
        );
    }
    let r = recant(&["profile", path, "--lift", "f", "--set", "x=1"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err
            .contains("--set requires a Recant source file, not --lift")
    );
}
