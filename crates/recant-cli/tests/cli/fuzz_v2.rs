//! `recant fuzz` v2 (#1416) through the real binary: typed input generation,
//! type-preserving shrinking, `--set` pins, named `--replay` and `--named`;
//! then (#1467) `--corpus DIR`, `--no-shrink` and `--max-attempts N`.

use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;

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

fn ints(j: &Json) -> Vec<i64> {
    j.as_arr().iter().map(Json::as_i64).collect()
}

#[test]
fn fuzz_v2_generates_only_values_of_each_declared_type() {
    let file = program("in-type", IN_TYPE);
    let r = fuzz(&file, &["--iterations", "200", "--engine", "both"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.starts_with("PASS "), "{r:?}");
    let zeros = |at: usize, word: &str| {
        let mut ws = vec!["0"; 34];
        ws[at] = word;
        ws.join(",")
    };
    for (at, word) in [(0, "2"), (1, "256"), (2, "128"), (4, "32768")] {
        let r = fuzz(&file, &["--replay", &zeros(at, word)]);
        assert_eq!(r.code, Exit::Diagnostics, "{at}={word}: {r:?}");
        assert!(r.out.contains("ensures:"), "{r:?}");
    }
}

#[test]
fn fuzz_v2_reaches_wide_values_and_shrinks_each_type_toward_zero() {
    for (tag, ensures, want) in [
        ("u64", "wide <= 0xffffffff", "wide: 4294967296"),
        ("i64-tuple", "t.1 >=$ 0", "t: (0, -1)"),
        ("i8-min", "s8 >=$ -127", "s8: -128"),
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
    assert_eq!(fuzz(&file, &[]).code, Exit::Diagnostics);
    let r = fuzz(&file, &with_pins(&["--engine", "both"]));
    assert_eq!(r.code, Exit::Ok, "{r:?}");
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
        vec!["--set", "nope=1"],
        vec!["--set", "a[3]=1"],
        vec!["--set", "n8=256"],
        vec!["--set", "flag=2"],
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
    assert_eq!(fuzz(&unused, &["--replay", "{ x = 1 }"]).code, Exit::Ok);
    let contract_only = Temp::with(
        "fuzz-v2-contract-arr.rc",
        "edition \"2027\"\nx: u32\narr: [u8; 2]\nfn main()\n  ensures arr[1] < 200 {\n  x += 1\n}\n",
    );
    assert_eq!(
        fuzz(&contract_only, &["--set", "arr[1]=3", "--iterations", "16"]).code,
        Exit::Ok
    );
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
        let d = parse(&r.out);
        assert!(
            d.field("passed").as_bool()
                && d.field("iterations").as_i64() == 1
                && d.field("checked").as_i64() == 1
                && d.field("replay").as_arr().len() == 34
        );
    }
    let failing = program("named-replay-fail", "p.x != 3");
    let r = fuzz(&failing, &["--replay", "{ p.x = 3 }", "--named"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("replay start store:"), "{r:?}");
    assert!(named_input(&r).contains("p: { x: 3, y: 0 }"), "{r:?}");
    for spec in [
        "{ x = 1",
        "{ x = 1, x = 2 }",
        "{ nope = 1 }",
        "{ n8 = 256 }",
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
    assert!(!fuzz(&file, &["--json"]).out.contains("named_input"));
    let r = fuzz(&file, &["--json", "--named"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let d = parse(&r.out);
    let n = d.field("failure").field("named_input");
    assert_eq!(n.field("n8").as_i64(), 3);
    assert!(!n.field("flag").as_bool());
    assert_eq!(n.field("p"), &parse(r#"{"x":0,"y":0}"#));
    assert_eq!(ints(n.field("t")), [0, 0]);
    assert_eq!(&n.field("pts").as_arr()[1], &parse(r#"{"x":0,"y":0}"#));
    assert_eq!(n.field("bytes").as_arr().len(), 3);
    assert_eq!(fuzz(&file, &["--named", "--named"]).code, Exit::Usage);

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
    let d = parse(&r.out);
    let f = d.field("failure");
    assert_eq!(f.field("property").as_str(), "requires_exhausted");
    assert!(f.field("named_input").is_null());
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
fn fuzz_v2_corpus_saves_replays_and_passes_once_fixed() {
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
    let saved = dir.0.path().join(&names[0]);
    let saved_arg = saved.to_str().expect("path");
    assert_eq!(line(&first, "corpus saved: "), saved_arg);
    assert_eq!(
        std::fs::read_to_string(&saved).expect("seed"),
        "# property: ensures\n# seed: 42\n7,0\n"
    );
    let again = run(&file, &["--corpus", dir.arg(), "--json"]);
    assert_eq!(again.code, Exit::Diagnostics, "{again:?}");
    let d = parse(&again.out);
    let f = d.field("failure");
    assert_eq!(d.field("corpus_replayed").as_i64(), 1);
    assert_eq!(d.field("checked").as_i64(), 0);
    assert!(d.field("corpus_saved").is_null());
    assert_eq!(f.field("corpus_file").as_str(), saved_arg);
    assert!(!f.field("shrunk").as_bool());
    assert_eq!(ints(f.field("shrunk_input")), [7, 0]);
    assert_eq!(f.field("property").as_str(), "ensures");
    assert_eq!(d.field("max_attempts").as_i64(), 256 * 128 + 1024);

    let fixed = Temp::with("fuzz-corpus-fixed.rc", FIXED);
    let r = run(
        &fixed,
        &["--corpus", dir.arg(), "--iterations", "16", "--json"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let d = parse(&r.out);
    assert!(
        d.field("passed").as_bool()
            && d.field("corpus_replayed").as_i64() == 1
            && d.field("checked").as_i64() == 16
            && d.field("corpus_saved").is_null()
            && d.field("failure").is_null()
    );
}

#[test]
fn fuzz_v2_corpus_order_skips_and_bad_seeds() {
    let file = Temp::with("fuzz-corpus-order.rc", BUGGY);
    let dir = Dir::new("corpus-order");
    dir.seed("a.seed", "# passes\n\n  0x1 , 0X2  \n");
    dir.seed("b.seed", "# fails first\n8,0\n");
    dir.seed("notes.txt", "not a seed\n");
    std::fs::create_dir_all(dir.0.path().join("sub.seed")).expect("subdir");
    let r = run(&file, &["--corpus", dir.arg(), "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let d = parse(&r.out);
    let b = dir.0.path().join("b.seed");
    assert_eq!(d.field("corpus_replayed").as_i64(), 2);
    assert_eq!(d.field("checked").as_i64(), 0);
    assert_eq!(
        d.field("failure").field("corpus_file").as_str(),
        b.to_str().expect("path")
    );
    assert_eq!(ints(d.field("failure").field("shrunk_input")), [8, 0]);

    for (name, text, want) in [
        ("bad.seed", "1,x\n", "is not a word"),
        ("empty.seed", "# only a comment\n\n", "no data line"),
        ("short.seed", "1\n", "has 1 words; expected 2"),
    ] {
        let dir = Dir::new("corpus-bad");
        dir.seed(name, text);
        let r = run(&file, &["--corpus", dir.arg()]);
        assert_eq!(r.code, Exit::Usage, "{name}: {r:?}");
        assert!(r.err.contains(name) && r.err.contains(want), "{r:?}");
    }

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
    let d = parse(&r.out);
    assert!(
        d.field("passed").as_bool()
            && d.field("corpus_replayed").as_i64() == 1
            && d.field("skipped_requires").as_i64() >= 1
    );

    let empty = Temp::with(
        "fuzz-corpus-empty.rc",
        "procedure main\n ensures 0 == 1\n skip\n",
    );
    let dir = Dir::new("corpus-empty");
    assert_eq!(
        run(&empty, &["--corpus", dir.arg()]).code,
        Exit::Diagnostics
    );
    assert_eq!(dir.names(), ["fail-cbf29ce484222325.seed"]);
    let again = run(&empty, &["--corpus", dir.arg(), "--json"]);
    assert_eq!(again.code, Exit::Diagnostics, "{again:?}");
    let d = parse(&again.out);
    assert!(
        d.field("corpus_replayed").as_i64() == 1
            && ints(d.field("failure").field("shrunk_input")).is_empty()
            && !d.field("failure").field("shrunk").as_bool()
    );
}

#[test]
fn fuzz_v2_no_shrink_max_attempts_and_usage_errors() {
    let file = Temp::with("fuzz-no-shrink.rc", BUGGY);
    let raw = run(&file, &["--no-shrink"]);
    assert_eq!(raw.code, Exit::Diagnostics, "{raw:?}");
    let raw_store = line(&raw, "raw start store: ");
    assert!(!raw.out.contains("shrunk start store"), "{raw:?}");
    let raw_words: Vec<i64> = raw_store
        .trim_matches(['[', ']'])
        .split(", ")
        .map(|w| w.parse().expect("word"))
        .collect();
    assert!(raw_words.iter().sum::<i64>() > 7, "{raw_store}");
    let d = parse(&run(&file, &["--no-shrink", "--json"]).out);
    let f = d.field("failure");
    assert!(!f.field("shrunk").as_bool() && f.field("corpus_file").is_null());
    assert_eq!(ints(f.field("shrunk_input")), raw_words);
    let d = parse(&run(&file, &["--json"]).out);
    assert!(
        d.field("failure").field("shrunk").as_bool()
            && ints(d.field("failure").field("shrunk_input")) == [7, 0]
    );

    let sparse = Temp::with(
        "fuzz-max-attempts.rc",
        "a b\nprocedure main\n requires a <= 2\n ensures old(a) < 100\n a += b; a -= b\n",
    );
    let dir = Dir::new("corpus-attempts");
    let low = run(
        &sparse,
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
    let d = parse(&low.out);
    let f = d.field("failure");
    assert_eq!(f.field("property").as_str(), "requires_exhausted");
    assert_eq!(d.field("max_attempts").as_i64(), 8);
    assert!(!f.field("shrunk").as_bool() && d.field("corpus_saved").is_null());
    assert_eq!(
        d.field("checked").as_i64() + d.field("skipped_requires").as_i64(),
        8
    );
    assert!(!dir.0.path().exists());

    let high = run(
        &sparse,
        &["--iterations", "8", "--max-attempts", "0x3e8", "--json"],
    );
    assert_eq!(high.code, Exit::Ok, "{high:?}");
    let d = parse(&high.out);
    assert!(
        d.field("passed").as_bool()
            && d.field("checked").as_i64() == 8
            && d.field("max_attempts").as_i64() == 1000
    );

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
        (&["--max-attempts", "0"][..], "--max-attempts"),
    ] {
        let r = run(&file, extra);
        assert_eq!(r.code, Exit::Usage, "{extra:?}: {r:?}");
        assert!(r.err.contains(want), "{extra:?}: {r:?}");
    }
}
