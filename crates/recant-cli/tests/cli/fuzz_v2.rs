//! `recant fuzz` v2 (#1416) through the real binary: typed input generation,
//! type-preserving shrinking, `--set` pins, named `--replay` and `--named`;
//! then (#1467) `--corpus DIR`, `--no-shrink` and `--max-attempts N`.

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

const BUGGY: &str = "a b\nprocedure main\n ensures old(a) < 7\n a += b; a -= b\n";
const FIXED: &str = "a b\nprocedure main\n ensures a == old(a)\n a += b; a -= b\n";

struct Dir(Temp);

impl Dir {
    fn new(tag: &str) -> Dir {
        Dir(Temp::new(tag))
    }

    fn arg(&self) -> &str {
        self.0.path().to_str().expect("path")
    }

    fn seed(&self, name: &str, text: &str) {
        std::fs::create_dir_all(self.0.path()).expect("corpus dir");
        std::fs::write(self.0.path().join(name), text).expect("seed file");
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.path())
            .expect("corpus dir")
            .map(|e| e.expect("entry").file_name().into_string().expect("utf-8"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.path());
    }
}

fn run(file: &Temp, extra: &[&str]) -> Ran {
    let mut args = vec!["fuzz", file.path().to_str().expect("path"), "--seed", "42"];
    args.extend_from_slice(extra);
    recant(&args)
}

fn line<'a>(r: &'a Ran, prefix: &str) -> &'a str {
    r.out
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("{prefix} line: {r:?}"))
}

#[test]
fn fuzz_v2_corpus_saves_a_failure_and_replays_it_first() {
    let file = Temp::with("fuzz-corpus.rc", BUGGY);
    let dir = Dir::new("corpus-save");
    let first = run(&file, &["--corpus", dir.arg()]);
    assert_eq!(first.code, Exit::Diagnostics, "{first:?}");
    assert!(first.out.contains("corpus_replayed=0 "), "{first:?}");
    assert!(
        first.out.contains("shrunk start store: [7, 0]"),
        "{first:?}"
    );
    let names = dir.names();
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(names[0].starts_with("fail-") && names[0].len() == "fail-".len() + 16 + 5);
    let saved = dir.0.path().join(&names[0]);
    let saved_arg = saved.to_str().expect("path");
    assert_eq!(line(&first, "corpus saved: "), saved_arg);
    assert_eq!(
        std::fs::read_to_string(&saved).expect("seed"),
        "# property: ensures\n# seed: 42\n7,0\n"
    );
    let again = run(&file, &["--corpus", dir.arg(), "--json"]);
    assert_eq!(again.code, Exit::Diagnostics, "{again:?}");
    json(
        &again.out,
        &format!(
            "f=d['failure']\nassert d['corpus_replayed']==1 and d['checked']==0, d\n\
             assert d['corpus_saved'] is None and f['corpus_file']=={saved_arg:?}, d\n\
             assert f['shrunk'] is False and f['shrunk_input']==[7,0], d\n\
             assert f['property']=='ensures' and d['max_attempts']==256*128+1024, d"
        ),
    );
    let human = run(&file, &["--corpus", dir.arg()]);
    assert!(
        human.out.contains("corpus start store: [7, 0]"),
        "{human:?}"
    );
    assert_eq!(line(&human, "corpus file: "), saved_arg);
    assert!(!human.out.contains("corpus saved:"), "{human:?}");
    assert_eq!(dir.names(), names);
    let fresh = Dir::new("corpus-json");
    let saved = run(&file, &["--corpus", fresh.arg(), "--json"]);
    json(
        &saved.out,
        &format!(
            "f=d['failure']\nassert d['corpus_replayed']==0 and f['shrunk'] is True, d\n\
             assert f['corpus_file'] is None and d['corpus_saved']=={:?}, d",
            fresh.0.path().join(&names[0]).to_str().expect("path")
        ),
    );
}

#[test]
fn fuzz_v2_corpus_passes_once_the_bug_is_fixed() {
    let dir = Dir::new("corpus-fixed");
    let buggy = Temp::with("fuzz-corpus-buggy.rc", BUGGY);
    assert_eq!(
        run(&buggy, &["--corpus", dir.arg()]).code,
        Exit::Diagnostics
    );
    let fixed = Temp::with("fuzz-corpus-fixed.rc", FIXED);
    let r = run(
        &fixed,
        &["--corpus", dir.arg(), "--iterations", "32", "--json"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r.out,
        "assert d['passed'] and d['corpus_replayed']==1 and d['checked']==32, d\n\
         assert d['corpus_saved'] is None and d['failure'] is None, d",
    );
    let human = run(&fixed, &["--corpus", dir.arg(), "--iterations", "32"]);
    assert!(human.out.starts_with("PASS "), "{human:?}");
    assert!(human.out.contains(" corpus_replayed=1 "), "{human:?}");
    assert_eq!(dir.names().len(), 1);
}

#[test]
fn fuzz_v2_corpus_replays_seeds_in_name_order() {
    let file = Temp::with("fuzz-corpus-order.rc", BUGGY);
    let dir = Dir::new("corpus-order");
    dir.seed("a.seed", "# passes\n\n  0x1 , 0X2  \n");
    dir.seed("b.seed", "# fails first\n8,0\n");
    dir.seed("c.seed", "9,0\n");
    dir.seed("notes.txt", "not a seed\n");
    dir.seed("seed", "nor this\n");
    std::fs::create_dir_all(dir.0.path().join("sub.seed")).expect("subdir");
    let r = run(&file, &["--corpus", dir.arg(), "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let b = dir.0.path().join("b.seed");
    json(
        &r.out,
        &format!(
            "f=d['failure']\nassert d['corpus_replayed']==2 and d['checked']==0, d\n\
             assert f['corpus_file']=={:?} and f['shrunk_input']==[8,0], d",
            b.to_str().expect("path")
        ),
    );
    let human = run(&file, &["--corpus", dir.arg()]);
    assert!(
        human.out.contains("corpus start store: [8, 0]"),
        "{human:?}"
    );
}

#[test]
fn fuzz_v2_corpus_rejects_bad_seed_files() {
    let file = Temp::with("fuzz-corpus-bad.rc", BUGGY);
    for (name, text, want) in [
        ("bad.seed", "1,x\n", "is not a word"),
        ("empty.seed", "# only a comment\n\n", "no data line"),
        ("two.seed", "1,2\n3,4\n", "more than one data line"),
        ("short.seed", "1\n", "has 1 words; expected 2"),
        ("long.seed", "[]\n", "has 0 words; expected 2"),
    ] {
        let dir = Dir::new("corpus-bad");
        dir.seed("a.seed", "1,2\n");
        dir.seed(name, text);
        let r = run(&file, &["--corpus", dir.arg()]);
        assert_eq!(r.code, Exit::Usage, "{name}: {r:?}");
        assert!(
            r.err.contains(name) && r.err.contains(want),
            "{name}: {r:?}"
        );
        assert_eq!(r.out, "", "{name}: {r:?}");
    }
    let plain = Temp::with("corpus-plain", "1,2\n");
    let r = run(&file, &["--corpus", plain.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("is not a directory"), "{r:?}");
}

#[test]
fn fuzz_v2_corpus_skips_seeds_outside_requires_and_pins() {
    let guarded = Temp::with(
        "fuzz-corpus-requires.rc",
        "a b\nprocedure main\n requires a <= 9\n ensures old(a) < 100\n a += b; a -= b\n",
    );
    let dir = Dir::new("corpus-requires");
    dir.seed("a.seed", "500,0\n");
    dir.seed("b.seed", "3,0\n");
    let r = run(
        &guarded,
        &["--corpus", dir.arg(), "--iterations", "16", "--json"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r.out,
        "assert d['passed'] and d['corpus_replayed']==1 and d['skipped_requires']>=1, d",
    );
    let named = Temp::with(
        "fuzz-corpus-pins.rc",
        "edition \"2027\"\nx: u32\ny: u32\nfn main()\n  ensures old(x) < 7 {\n  y += 1\n}\n",
    );
    let dir = Dir::new("corpus-pins");
    dir.seed("a.seed", "9,0\n");
    dir.seed("b.seed", "1,5\n");
    let pinned = run(
        &named,
        &[
            "--corpus",
            dir.arg(),
            "--iterations",
            "16",
            "--set",
            "x=1",
            "--json",
        ],
    );
    assert_eq!(pinned.code, Exit::Ok, "{pinned:?}");
    json(
        &pinned.out,
        "assert d['passed'] and d['corpus_replayed']==1 and d['skipped_requires']==0, d",
    );
    let unpinned = run(&named, &["--corpus", dir.arg(), "--iterations", "16"]);
    assert_eq!(unpinned.code, Exit::Diagnostics, "{unpinned:?}");
    assert!(
        unpinned.out.contains("corpus start store: [9, 0]"),
        "{unpinned:?}"
    );
}

#[test]
fn fuzz_v2_corpus_saves_and_replays_an_empty_store() {
    let file = Temp::with(
        "fuzz-corpus-empty.rc",
        "procedure main\n ensures 0 == 1\n skip\n",
    );
    let dir = Dir::new("corpus-empty");
    let first = run(&file, &["--corpus", dir.arg()]);
    assert_eq!(first.code, Exit::Diagnostics, "{first:?}");
    assert_eq!(dir.names(), ["fail-cbf29ce484222325.seed"]);
    let seed = dir.0.path().join("fail-cbf29ce484222325.seed");
    assert!(
        std::fs::read_to_string(&seed)
            .expect("seed")
            .ends_with("\n[]\n")
    );
    let again = run(&file, &["--corpus", dir.arg(), "--json"]);
    assert_eq!(again.code, Exit::Diagnostics, "{again:?}");
    json(
        &again.out,
        "f=d['failure']\nassert d['corpus_replayed']==1 and d['checked']==0, d\n\
         assert f['shrunk_input']==[] and f['shrunk'] is False and d['corpus_saved'] is None, d",
    );
}

#[test]
fn fuzz_v2_no_shrink_keeps_the_raw_counterexample() {
    let file = Temp::with("fuzz-no-shrink.rc", BUGGY);
    let raw = run(&file, &["--no-shrink"]);
    assert_eq!(raw.code, Exit::Diagnostics, "{raw:?}");
    let raw_store = line(&raw, "raw start store: ");
    assert!(!raw.out.contains("shrunk start store"), "{raw:?}");
    let shrunk = run(&file, &[]);
    assert_eq!(line(&shrunk, "shrunk start store: "), "[7, 0]");
    let sum = |s: &str| -> u64 {
        s.trim_matches(['[', ']'])
            .split(", ")
            .map(|w| w.parse::<u64>().expect("word"))
            .sum()
    };
    assert!(sum(raw_store) > 7, "{raw_store}");
    json(
        &run(&file, &["--no-shrink", "--json"]).out,
        &format!(
            "f=d['failure']\nassert f['shrunk'] is False and f['corpus_file'] is None, d\n\
             assert str(f['shrunk_input']).replace(' ','')=={:?}, d",
            raw_store.replace(' ', "")
        ),
    );
    json(
        &run(&file, &["--json"]).out,
        "f=d['failure']\nassert f['shrunk'] is True and f['shrunk_input']==[7,0], d",
    );
    let replay = run(&file, &["--replay", "7,0", "--json"]);
    json(&replay.out, "assert d['failure']['shrunk'] is False, d");
}

#[test]
fn fuzz_v2_max_attempts_caps_sparse_requires() {
    let file = Temp::with(
        "fuzz-max-attempts.rc",
        "a b\nprocedure main\n requires a <= 2\n ensures old(a) < 100\n a += b; a -= b\n",
    );
    let dir = Dir::new("corpus-attempts");
    let low = run(
        &file,
        &[
            "--iterations",
            "8",
            "--max-attempts",
            "8",
            "--corpus",
            dir.arg(),
            "--json",
        ],
    );
    assert_eq!(low.code, Exit::Diagnostics, "{low:?}");
    json(
        &low.out,
        "f=d['failure']\nassert f['property']=='requires_exhausted' and d['max_attempts']==8, d\n\
         assert f['shrunk'] is False and d['corpus_saved'] is None, d\n\
         assert d['checked']+d['skipped_requires']==8, d\n\
         assert '--max-attempts 8' in f['detail'] and 'attempt cap 8 reached' in f['detail'], d",
    );
    assert!(
        !dir.0.path().exists(),
        "nothing saved on requires_exhausted"
    );
    let high = run(
        &file,
        &["--iterations", "8", "--max-attempts", "0x3e8", "--json"],
    );
    assert_eq!(high.code, Exit::Ok, "{high:?}");
    json(
        &high.out,
        "assert d['passed'] and d['checked']==8 and d['max_attempts']==1000, d",
    );
    for bad in ["0", "x", "-1", ""] {
        let r = run(&file, &["--max-attempts", bad]);
        assert_eq!(r.code, Exit::Usage, "{bad}: {r:?}");
    }
}

#[test]
fn fuzz_v2_corpus_no_shrink_and_max_attempts_usage_errors() {
    let file = Temp::with("fuzz-v2-flags.rc", BUGGY);
    for (extra, want) in [
        (
            &["--corpus", "c", "--replay", "1,2"][..],
            "--corpus cannot be combined with --replay",
        ),
        (
            &["--no-shrink", "--replay", "1,2"][..],
            "--no-shrink cannot be combined with --replay",
        ),
        (
            &["--max-attempts", "9", "--replay", "1,2"][..],
            "--max-attempts cannot be combined with --replay",
        ),
        (
            &["--corpus", "a", "--corpus", "b"][..],
            "--corpus is given twice",
        ),
        (
            &["--no-shrink", "--no-shrink"][..],
            "--no-shrink is given twice",
        ),
        (
            &["--max-attempts", "9", "--max-attempts", "9"][..],
            "--max-attempts is given twice",
        ),
        (&["--corpus", ""][..], "--corpus needs a directory"),
        (&["--corpus"][..], "--corpus needs a value"),
        (&["--max-attempts"][..], "--max-attempts needs a value"),
    ] {
        let r = run(&file, extra);
        assert_eq!(r.code, Exit::Usage, "{extra:?}: {r:?}");
        assert!(r.err.contains(want), "{extra:?}: {r:?}");
    }
}

#[test]
fn fuzz_v2_corpus_flags_in_help_completions_and_man() {
    let help = recant(&["--help"]);
    for want in [
        "[--corpus DIR] [--no-shrink] [--max-attempts N]",
        "--replay W,W,...",
    ] {
        assert!(help.out.contains(want), "{want}");
    }
    for shell in ["bash", "zsh", "fish"] {
        let out = recant(&["completions", shell]).out;
        for flag in ["corpus", "no-shrink", "max-attempts"] {
            assert!(out.contains(flag), "{shell}: {flag}");
        }
    }
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    for flag in ["corpus", "no\\-shrink", "max\\-attempts"] {
        assert!(
            man.out.contains(flag) || man.out.contains(&flag.replace('\\', "")),
            "{flag}"
        );
    }
}
