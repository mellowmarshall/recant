//! `recant fuzz` v2 (#1416) through the real binary: typed input generation,
//! type-preserving shrinking, `--set` pins, named `--replay` and `--named`.

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const DECLS: &str = "edition \"2027\"
struct Point { x: i32, y: i8 }
flag: bool
n8: u8
s8: i8
n16: u16
s16: i16
x: u32
wide: u64
swide: i64
p: Point
t: (u32, i64)
bytes: [u8; 3]
a: [u32; 3]
wa: [u64; 2]
pts: [Point; 2]
";

const BODY: &str = "{
  a[0] += 1;
  bytes[0] += 1;
  wa[0] += 1;
  pts[0].x += 1
}
";

const IN_TYPE: &str = "flag == !!flag && n8 <= 255 && n16 <= 65535 \
&& s8 <=$ 127 && s8 >=$ -128 && s16 <=$ 32767 && s16 >=$ -32768 \
&& p.y <=$ 127 && p.y >=$ -128 && bytes[1] <= 255 && bytes[2] <= 255 \
&& pts[1].y <=$ 127 && pts[1].y >=$ -128";

const PINS: [&str; 7] = [
    "x=9",
    "p.y=-4",
    "t.1=-5",
    "wide=0x100000001",
    "a[1]=7",
    "pts[1].y=-2",
    "bytes[2]=200",
];

const PINNED: &str = "x == 9 && p.y == -4 && t.1 == -5 && wide == 0x100000001 \
&& a[1] == 7 && pts[1].y == -2 && bytes[2] == 200";

fn program(tag: &str, ensures: &str) -> Temp {
    Temp::with(
        &format!("fuzz-v2-{tag}.rc"),
        &format!("{DECLS}fn main()\n  ensures {ensures} {BODY}"),
    )
}

fn fuzz(file: &Temp, extra: &[&str]) -> Ran {
    let mut args = vec!["fuzz", file.path().to_str().expect("path"), "--seed", "42"];
    if !extra.contains(&"--iterations") {
        args.extend(["--iterations", "64"]);
    }
    args.extend_from_slice(extra);
    recant(&args)
}

fn with_pins<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args: Vec<&str> = PINS.iter().flat_map(|p| ["--set", *p]).collect();
    args.extend_from_slice(extra);
    args
}

fn named_input(r: &Ran) -> &str {
    r.out
        .lines()
        .find_map(|l| l.strip_prefix("named_input: "))
        .unwrap_or_else(|| panic!("named_input line: {r:?}"))
}

fn replay_words(r: &Ran) -> String {
    r.out
        .lines()
        .find_map(|l| l.strip_prefix("replay: "))
        .and_then(|l| l.split(" --replay ").nth(1))
        .unwrap_or_else(|| panic!("replay command: {r:?}"))
        .to_owned()
}

fn json(output: &str, checks: &str) {
    let mut child = Command::new("python3")
        .args([
            "-c",
            &format!("import json,sys\nd=json.loads(sys.stdin.read())\n{checks}"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(output.as_bytes())
        .expect("write");
    let result = child.wait_with_output().expect("python3");
    assert!(
        result.status.success(),
        "{}\ninput: {output}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn fuzz_v2_generates_only_values_of_each_declared_type() {
    let file = program("in-type", IN_TYPE);
    for engine in ["mir", "emu", "both"] {
        let r = fuzz(&file, &["--iterations", "1500", "--engine", engine]);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.starts_with("PASS "), "{r:?}");
    }
    let zeros = |at: usize, word: &str| {
        let mut ws = vec!["0"; 34];
        ws[at] = word;
        ws.join(",")
    };
    for (at, word) in [(0, "2"), (1, "256"), (2, "128"), (3, "65536"), (4, "32768")] {
        let r = fuzz(&file, &["--replay", &zeros(at, word)]);
        assert_eq!(r.code, Exit::Diagnostics, "{at}={word}: {r:?}");
        assert!(r.out.contains("ensures:"), "{r:?}");
    }
}

#[test]
fn fuzz_v2_reaches_wide_values_and_shrinks_each_type_toward_zero() {
    for (tag, ensures, want) in [
        ("u64", "wide <= 0xffffffff", "wide: 4294967296"),
        ("u64-array", "wa[1] <= 0xffffffff", "wa: [0, 4294967296]"),
        ("i64", "swide >=$ 0", "swide: -1"),
        ("i64-tuple", "t.1 >=$ 0", "t: (0, -1)"),
        ("i8", "s8 >=$ 0", "s8: -1"),
        ("i8-min", "s8 >=$ -127", "s8: -128"),
        ("i16", "s16 >=$ -32767", "s16: -32768"),
        ("u8", "n8 < 255", "n8: 255"),
        ("u16", "n16 < 65535", "n16: 65535"),
        ("bool", "!flag", "flag: true"),
        ("i8-field", "p.y >=$ -100", "p: { x: 0, y: -101 }"),
    ] {
        let file = program(tag, ensures);
        let r = fuzz(&file, &["--named"]);
        assert_eq!(r.code, Exit::Diagnostics, "{tag}: {r:?}");
        assert!(r.out.contains("ensures:"), "{tag}: {r:?}");
        let named = named_input(&r);
        assert!(named.contains(want), "{tag}: {named}");
        let again = fuzz(&file, &["--replay", &replay_words(&r)]);
        assert_eq!(again.code, Exit::Diagnostics, "{tag}: {again:?}");
        assert!(again.out.contains("ensures:"), "{tag}: {again:?}");
    }
}

#[test]
fn fuzz_v2_set_pins_every_input_and_survives_shrinking() {
    let file = program("pins", PINNED);
    let r = fuzz(&file, &["--iterations", "500"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    for engine in ["mir", "emu", "both"] {
        let r = fuzz(
            &file,
            &with_pins(&["--iterations", "500", "--engine", engine]),
        );
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
    }
    let r = fuzz(
        &file,
        &["--set", "x=1", "--set", "x=9", "--iterations", "8"],
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let file = program("pins-shrink", &format!("{PINNED} && n8 < 3"));
    let r = fuzz(&file, &with_pins(&["--named"]));
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let named = named_input(&r);
    for want in [
        "flag: false, n8: 3, s8: 0",
        "x: 9, wide: 4294967297",
        "p: { x: 0, y: -4 }",
        "t: (0, -5)",
        "bytes: [0, 0, 200]",
        "a: [0, 7, 0]",
        "pts: [{ x: 0, y: 0 }, { x: 0, y: -2 }]",
    ] {
        assert!(named.contains(want), "{want}: {named}");
    }
    let again = fuzz(&file, &["--replay", &replay_words(&r)]);
    assert_eq!(again.code, Exit::Diagnostics, "{again:?}");
}

#[test]
fn fuzz_v2_set_usage_errors() {
    let file = program("set-usage", "x == x");
    for extra in [
        vec!["--set", "x=1", "--replay", "{}"],
        vec!["--replay", "{}", "--set", "x=1"],
        vec!["--set", "nope=1"],
        vec!["--set", "p=1"],
        vec!["--set", "a[3]=1"],
        vec!["--set", "a=1"],
        vec!["--set", "n8=256"],
        vec!["--set", "s8=-129"],
        vec!["--set", "flag=2"],
        vec!["--set", "x"],
        vec!["--set", "=1"],
        vec!["--set"],
        vec!["--seed", "1", "--seed", "2"],
    ] {
        let r = fuzz(&file, &extra);
        assert_eq!(r.code, Exit::Usage, "{extra:?}: {r:?}");
    }
    let unused = Temp::with(
        "fuzz-v2-unused.rc",
        "edition \"2027\"\nx: u32\narr: [u32; 2]\nfn main()\n  ensures x == x {\n  x += 1\n}\n",
    );
    let r = fuzz(&unused, &["--set", "arr[0]=1"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("never accesses it"), "{r:?}");
    let r = fuzz(&unused, &["--replay", "{ arr[1] = 1 }"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    let r = fuzz(&unused, &["--replay", "{ x = 1 }"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let contract_only = Temp::with(
        "fuzz-v2-contract-arr.rc",
        "edition \"2027\"\nx: u32\narr: [u8; 2]\nfn main()\n  ensures arr[1] < 200 {\n  x += 1\n}\n",
    );
    let r = fuzz(&contract_only, &["--set", "arr[1]=3", "--iterations", "16"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let r = fuzz(&contract_only, &["--replay", "{ arr[1] = 3 }"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let r = fuzz(&contract_only, &["--replay", "{ arr[1] = 200 }", "--named"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(named_input(&r).contains("arr: [0, 200]"), "{r:?}");
}

#[test]
fn fuzz_v2_named_replay_passes_reproduces_and_rejects_bad_stores() {
    let file = program("named-replay", "x == x");
    for spec in [
        "{ p.x = 3, wide = 0x100000001 }",
        "{}",
        "  { pts[1].y = -2, t.1 = -5, bytes[2] = 255, flag = true, }  ",
    ] {
        let r = fuzz(&file, &["--replay", spec, "--json"]);
        assert_eq!(r.code, Exit::Ok, "{spec}: {r:?}");
        json(
            &r.out,
            "assert d['passed'] and d['iterations'] == 1 and d['checked'] == 1 and len(d['replay']) == 34",
        );
    }
    let r = fuzz(&file, &["--replay", "{ p.x = 3, wide = 0x100000001 }"]);
    assert!(
        r.out.contains("replay=Some([0, 0, 0, 0, 0, 0, 1, 1,"),
        "{r:?}"
    );
    let failing = program("named-replay-fail", "p.x != 3");
    let r = fuzz(&failing, &["--replay", "{ p.x = 3 }", "--named"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("replay start store:"), "{r:?}");
    assert!(named_input(&r).contains("p: { x: 3, y: 0 }"), "{r:?}");
    for spec in [
        "{ x = 1",
        "{ x = 1 } junk",
        "{ x = 1, x = 2 }",
        "{ x = 1,, }",
        "{ nope = 1 }",
        "{ p = 1 }",
        "{ n8 = 256 }",
        "{ a[3] = 1 }",
        "{ x }",
        "{ { x = 1 } }",
    ] {
        let r = fuzz(&file, &["--replay", spec]);
        assert_eq!(r.code, Exit::Usage, "{spec}: {r:?}");
    }
}

#[test]
fn fuzz_v2_named_counterexamples_in_human_and_json() {
    let file = program("named-out", "n8 < 3");
    let plain = fuzz(&file, &[]);
    assert_eq!(plain.code, Exit::Diagnostics, "{plain:?}");
    assert!(!plain.out.contains("named_input"), "{plain:?}");
    let human = fuzz(&file, &["--named"]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(
        named_input(&human).starts_with("{ flag: false, n8: 3,"),
        "{human:?}"
    );
    assert!(human.out.contains(" --named --replay "), "{human:?}");
    let replayed = fuzz(&file, &["--named", "--replay", &replay_words(&human)]);
    assert_eq!(named_input(&replayed), named_input(&human));
    let flat = fuzz(&file, &["--json"]);
    assert!(!flat.out.contains("named_input"), "{flat:?}");
    let r = fuzz(&file, &["--json", "--named"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r.out,
        "n = d['failure']['named_input']\n\
         assert n['n8'] == 3 and n['flag'] is False and n['p'] == {'x': 0, 'y': 0}\n\
         assert n['t'] == [0, 0] and n['pts'][1] == {'x': 0, 'y': 0} and len(n['bytes']) == 3",
    );
    let r = fuzz(&file, &["--named", "--named"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    let none = program("named-exhausted", "x == x");
    let src = std::fs::read_to_string(none.path()).expect("read");
    let none = Temp::with(
        "fuzz-v2-exhausted.rc",
        &src.replace(
            "  ensures x == x",
            "  requires x == 1 && n8 == 2 && s8 == 3",
        ),
    );
    let r = fuzz(&none, &["--json", "--named", "--iterations", "2"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r.out,
        "f = d['failure']\nassert f['property'] == 'requires_exhausted' and f['named_input'] is None",
    );
    let r = fuzz(&none, &["--named", "--iterations", "2", "--set", "x=1"]);
    assert!(!r.out.contains("named_input"), "{r:?}");
    assert!(r.out.contains("--named --set 'x=1'"), "{r:?}");
}

#[test]
fn fuzz_v2_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for want in [
        "[--set PATH=VALUE ... | --replay W,W,... | --replay '{ PATH = VALUE, ... }']",
        "--set PATH=VALUE (repeatable, not with --replay) pins",
        "--named adds the decoded counterexample",
    ] {
        assert!(help.out.contains(want), "{want}");
    }
    for shell in ["bash", "zsh", "fish"] {
        let out = recant(&["completions", shell]).out;
        let fuzz = out
            .lines()
            .filter(|l| l.contains("fuzz") || l.contains("--set") || l.contains("--named"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(fuzz.contains("set") && fuzz.contains("named"), "{shell}");
    }
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(man.out.contains("fuzz pins it"), "{man:?}");
    assert!(man.out.contains("fuzz: counterexample"), "{man:?}");
}
