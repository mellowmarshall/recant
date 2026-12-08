//! `--set PATH=VALUE` on `run`, `debug`, `bench` and `profile`, and
//! `run --named` decoded output (#1392), through the real binary.

use crate::support::{Ran, Temp, recant, recant_in};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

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

fn python(stdin: &str, checks: &str) {
    let code = format!("import json,sys\nj = json.loads(sys.stdin.read())\n{checks}\n");
    let mut child = Command::new("python3")
        .args(["-I", "-c", &code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{stdin}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn set_and_named_cover_every_scalar_type_and_shape() {
    let file = Temp::with("named-shapes.rc", SHAPES);
    let path = file.path().to_str().unwrap();
    let human = ok(recant(&args("run", path, SETS, &["--named"])));
    let (line, named) = human.split_once('\n').unwrap();
    assert!(line.starts_with("[6, 255, 4294967168, 65535, 4294967294, 4294967254, 1, "));
    assert_eq!(named, NAMED);
    let json = ok(recant(&args("run", path, SETS, &["--named", "--json"])));
    python(
        &json,
        r#"
n = j['named']
assert j['ok'] and j['engine'] == 'mir' and 'final_store' in j
assert list(n) == ['x','n8','s8','n16','s16','neg','flag','wide','swide','p','s','t','a','grid','wa','ia','pts']
assert n['x'] == 6 and n['n8'] == 255 and n['s8'] == -128 and n['n16'] == 65535 and n['s16'] == -2
assert n['neg'] == -42 and n['flag'] is True and n['wide'] == 0x123456789abcdef1 and n['swide'] == -3
assert n['p'] == {'x': 3, 'y': -5} and n['s'] == {'a': 7, 'inner': {'y': 9}} and n['t'] == [1, -4]
assert n['a'] == [1, 0, 7] and n['grid'] == [[0, 2, 0], [0, 0, 6]]
assert n['wa'] == [0, 0x100000003] and n['ia'] == [-9, 0]
assert n['pts'] == [{'x': 0, 'y': -1}, {'x': 10, 'y': 0}]
v = j['vars']
assert v['wide__lo'] == 0x9abcdef1 and v['wide__hi'] == 0x12345678
assert v['swide__lo'] == 0xfffffffd and v['swide__hi'] == 0xffffffff
"#,
    );
}

#[test]
fn named_output_agrees_across_engines_opt_and_trace() {
    let file = Temp::with("named-parity.rc", SHAPES);
    let path = file.path().to_str().unwrap();
    for extra in [
        &["--engine", "mir"][..],
        &["--engine", "emu"],
        &["--opt"],
        &["--engine", "emu", "--opt"],
        &["--trace"],
    ] {
        let mut flags = vec!["--named"];
        flags.extend_from_slice(extra);
        let out = ok(recant(&args("run", path, SETS, &flags)));
        assert!(out.ends_with(NAMED), "{extra:?}\n{out}");
    }
    let emu = ok(recant(&args(
        "run",
        path,
        SETS,
        &["--named", "--json", "--engine", "emu", "--opt"],
    )));
    python(
        &emu,
        "assert j['engine'] == 'emu' and j['named']['wa'] == [0, 0x100000003] and j['named']['pts'][1]['x'] == 10",
    );
    let traced = ok(recant(&args(
        "run",
        path,
        SETS,
        &["--named", "--json", "--trace"],
    )));
    python(
        &traced,
        "assert j['events'] and j['named']['grid'] == [[0, 2, 0], [0, 0, 6]]",
    );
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
    python(&stop.out, "assert not j['ok'] and j['named'] is None");
    let empty = Temp::with("named-empty.rc", "edition \"2027\"\nfn main() {}\n");
    let path = empty.path().to_str().unwrap();
    assert_eq!(ok(recant(&["run", path, "--named"])), "[]\n(no globals)\n");
    python(
        &ok(recant(&["run", path, "--named", "--json"])),
        "assert j['named'] == {}",
    );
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
    python(
        records[0],
        "assert j['event'] == 'start' and j['vars']['x'] == 5 and j['vars']['wide__hi'] == 1 and 5 in j['memory']",
    );
    python(
        records[3],
        "assert j['command'] == 'status' and j['vars']['x'] == 6 and 6 in j['memory']",
    );
    let bench = ok(recant(&args(
        "bench",
        path,
        sets,
        &["--iterations", "2", "--warmup", "0", "--json"],
    )));
    python(
        &bench,
        "assert j['schema'] == 'recant.bench.v1' and j['results'][0]['counts']['forward_steps'] > 0",
    );
    let profile = ok(recant(&args("profile", path, sets, &["--json"])));
    python(
        &profile,
        "r = j['levels']['rmir']\nassert r['finished'] and r['outcome'].startswith('[6, ')",
    );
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
        (&["--set", "=1"], "empty path"),
        (&["--set", "x="], "empty value"),
        (&["--set"], "needs a value"),
        (&["--set", "nope=1"], "unknown variable `nope`"),
        (&["--set", "p.z=1"], "unknown field `z`"),
        (&["--set", "a[3]=1"], "out of bounds"),
        (&["--set", "pts[2].x=1"], "out of bounds"),
        (&["--set", "grid[1]=1"], "2 dimension(s) but 1"),
        (&["--set", "grid[0][0][0]=1"], "2 dimension(s) but 3"),
        (&["--set", "p=1"], "select one scalar field"),
        (&["--set", "a=1"], "select one element"),
        (&["--set", "pts.x=1"], "select an element"),
        (&["--set", "x[0]=1"], "not an array"),
        (&["--set", "a[1=1"], "malformed index"),
        (&["--set", "a[x]=1"], "not a non-negative integer"),
        (&["--set", "p..x=1"], "malformed path segment"),
        (&["--set", "n8=256"], "out of range for u8"),
        (&["--set", "s8=-129"], "out of range for i8"),
        (&["--set", "flag=2"], "not a bool"),
        (&["--set", "x=-1"], "out of range for u32"),
        (&["--set", "x=five"], "not a decimal or 0x hex integer"),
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
        let r = recant(&[cmd, path, "--set", "n8=256"]);
        assert_eq!(r.code, Exit::Usage, "{cmd}: {r:?}");
    }
    let r = recant(&["profile", path, "--lift", "f", "--set", "x=1"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err
            .contains("--set requires a Recant source file, not --lift")
    );
}

#[test]
fn help_man_and_completions_list_set_and_named() {
    let help = ok(recant(&["--help"]));
    assert!(help.contains("--set PATH=VALUE") && help.contains("--named"));
    let man = ok(recant(&["man", "recant"]));
    assert!(man.contains("\\-\\-set") && man.contains("\\-\\-named"));
    for shell in ["bash", "zsh", "fish"] {
        let out = ok(recant(&["completions", shell]));
        assert!(out.contains("set") && out.contains("named"), "{shell}");
    }
}
