#![doc = "Command-line tests of recant-emu v2: --json, --stats, --round-trip, --trace-limit and the initial-state overrides, run against the built binary."]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn programs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("programs")
}

fn emu(args: &[&str], file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg(file)
        .output()
        .expect("run recant-emu")
}

fn program(name: &str, args: &[&str]) -> Output {
    emu(args, &programs().join(name))
}

fn ok(out: &Output) -> String {
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).unwrap()
}

fn failed(out: &Output) -> (String, String) {
    assert!(
        !out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    (
        String::from_utf8(out.stdout.clone()).unwrap(),
        String::from_utf8(out.stderr.clone()).unwrap(),
    )
}

fn rejected(args: &[&str], file: &str, message: &str) {
    let (stdout, stderr) = failed(&program(file, args));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains(message), "{args:?}: {stderr}");
    assert!(stderr.contains("usage: recant-emu"), "{stderr}");
}

/// A source file in the temp directory, removed on drop.
struct Source(PathBuf);

impl Source {
    fn new(name: &str, text: &str) -> Source {
        let path =
            std::env::temp_dir().join(format!("recant-emu-cli-v2-{}-{name}.s", std::process::id()));
        fs::write(&path, text).unwrap();
        Source(path)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

const STATS_PROGRAM: &str = "\
.mem 4
.input 7
        ADDI  r1, 3
        ADDI  r2, 2
        EXCH  r1, [r2]
s0:     BRA   t0
t0:     CBRA  s0
        SWAP  r3, r4
        PARK  r5
        PARKZ r6
        WAKEZ r6
        WAKE  r5
        IN_EXCH r7
        OUT_COMMIT r7
        SLLX  r8, r7, 1
        BURN  r8
        HALT
";

#[derive(Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn parse(text: &str) -> Json {
        let mut p = Parser {
            s: text.trim_end().as_bytes(),
            i: 0,
        };
        let v = p.value();
        assert_eq!(p.i, p.s.len(), "trailing text in {text}");
        v
    }

    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(members) => members
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .unwrap_or_else(|| panic!("no member `{key}` in {self:?}")),
            _ => panic!("not an object: {self:?}"),
        }
    }

    fn has(&self, key: &str) -> bool {
        matches!(self, Json::Obj(m) if m.iter().any(|(k, _)| k == key))
    }

    fn at(&self, path: &str) -> &Json {
        path.split('.').fold(self, |v, k| v.get(k))
    }

    fn num(&self, path: &str) -> i64 {
        match self.at(path) {
            Json::Num(n) => *n,
            v => panic!("{path} is not a number: {v:?}"),
        }
    }

    fn str(&self, path: &str) -> &str {
        match self.at(path) {
            Json::Str(s) => s,
            v => panic!("{path} is not a string: {v:?}"),
        }
    }

    fn bool(&self, path: &str) -> bool {
        match self.at(path) {
            Json::Bool(b) => *b,
            v => panic!("{path} is not a bool: {v:?}"),
        }
    }

    fn arr(&self, path: &str) -> &[Json] {
        match self.at(path) {
            Json::Arr(a) => a,
            v => panic!("{path} is not an array: {v:?}"),
        }
    }
}

/// A strict parser for the JSON subset the emulator writes (integers only).
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> u8 {
        *self.s.get(self.i).expect("unexpected end of JSON")
    }

    fn eat(&mut self, b: u8) {
        assert_eq!(self.peek() as char, b as char, "at byte {}", self.i);
        self.i += 1;
    }

    fn lit(&mut self, word: &str, v: Json) -> Json {
        assert!(
            self.s[self.i..].starts_with(word.as_bytes()),
            "at byte {}",
            self.i
        );
        self.i += word.len();
        v
    }

    fn value(&mut self) -> Json {
        match self.peek() {
            b'{' => {
                self.eat(b'{');
                let mut members = Vec::new();
                if self.peek() != b'}' {
                    loop {
                        let k = self.string();
                        self.eat(b':');
                        members.push((k, self.value()));
                        if self.peek() == b'}' {
                            break;
                        }
                        self.eat(b',');
                    }
                }
                self.eat(b'}');
                Json::Obj(members)
            }
            b'[' => {
                self.eat(b'[');
                let mut items = Vec::new();
                if self.peek() != b']' {
                    loop {
                        items.push(self.value());
                        if self.peek() == b']' {
                            break;
                        }
                        self.eat(b',');
                    }
                }
                self.eat(b']');
                Json::Arr(items)
            }
            b'"' => Json::Str(self.string()),
            b't' => self.lit("true", Json::Bool(true)),
            b'f' => self.lit("false", Json::Bool(false)),
            b'n' => self.lit("null", Json::Null),
            _ => {
                let start = self.i;
                if self.peek() == b'-' {
                    self.i += 1;
                }
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.i]).unwrap();
                Json::Num(
                    text.parse()
                        .unwrap_or_else(|_| panic!("bad number `{text}`")),
                )
            }
        }
    }

    fn string(&mut self) -> String {
        self.eat(b'"');
        let mut out = Vec::new();
        loop {
            let b = self.peek();
            self.i += 1;
            match b {
                b'"' => break,
                b'\\' => {
                    let e = self.peek();
                    self.i += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(&self.s[self.i..self.i + 4]).unwrap();
                            let c = char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap();
                            self.i += 4;
                            out.extend(c.to_string().bytes());
                        }
                        _ => panic!("bad escape at byte {}", self.i),
                    }
                }
                b if b < 0x20 => panic!("raw control character at byte {}", self.i),
                b => out.push(b),
            }
        }
        String::from_utf8(out).unwrap()
    }
}

fn json(out: &Output) -> Json {
    let text = String::from_utf8(out.stdout.clone()).unwrap();
    assert_eq!(text.lines().count(), 1, "one JSON line: {text}");
    Json::parse(&text)
}

#[test]
fn json_run_reports_the_stop_and_the_state() {
    let out = program("ex_loop.s", &["--json"]);
    ok(&out);
    let j = json(&out);
    assert_eq!(j.str("mode"), "run");
    assert_eq!(j.str("status"), "stopped");
    assert_eq!(j.str("trap"), "THalt");
    assert_eq!(j.num("steps"), 21);
    assert_eq!(j.num("pc"), 5);
    assert_eq!(j.num("br"), 0);
    assert_eq!(j.str("dir"), "fwd");
    assert_eq!(j.num("regs.r2"), 15);
    assert_eq!(
        j.get("regs"),
        &Json::Obj(vec![("r2".into(), Json::Num(15))])
    );
    assert!(!j.has("trace") && !j.has("stats"));

    let limit = program("ex_loop.s", &["--json", "--steps", "5"]);
    let j = json(&limit);
    assert_eq!(j.str("status"), "running");
    assert_eq!(j.get("trap"), &Json::Null);
    assert_eq!(j.num("steps"), 5);
    assert_eq!(j.num("br"), -3);
}

#[test]
fn json_backward_run_reports_the_backward_direction() {
    let j = json(&program("ex_loop.s", &["--json", "--backward", "--trace"]));
    assert_eq!(j.str("dir"), "bwd");
    assert_eq!(j.str("trap"), "TPc");
    assert_eq!(j.num("steps"), 0);
    let trace = j.arr("trace");
    assert_eq!(trace.len(), 1);
    assert_eq!(trace[0].str("dir"), "B");
    assert_eq!(trace[0].str("stop"), "TPc");
    assert!(!j.bool("trace_truncated"));
}

#[test]
fn json_check_reports_success_and_failure_on_stdout() {
    let out = program("ex_loop.s", &["--check", "--json"]);
    ok(&out);
    let j = json(&out);
    assert_eq!(j.str("mode"), "check");
    assert!(j.bool("ok"));
    assert_eq!(j.str("run.trap"), "THalt");
    assert_eq!(j.num("run.steps"), 21);
    assert_eq!(j.str("back.trap"), "TPc");
    assert_eq!(j.num("back.steps"), 21);

    let bad = program("ex_loop.s", &["--check", "--json", "--backward"]);
    failed(&bad);
    let j = json(&bad);
    assert!(!j.bool("ok"));
    assert!(j.str("error").contains("expected 5"), "{j:?}");
}

#[test]
fn json_disasm_lists_every_word() {
    let out = program("op_park.s", &["--disasm", "--json"]);
    let j = json(&out);
    assert_eq!(j.str("mode"), "disasm");
    let instrs = j.arr("instructions");
    assert_eq!(instrs.len(), 4);
    assert_eq!(instrs[0].num("pc"), 0);
    assert_eq!(instrs[0].str("text"), "ADDI r1, 9");
    let word = instrs[0].num("word");
    assert_eq!(instrs[0].str("hex"), format!("{word:#010x}"));
    assert_eq!(instrs[3].str("text"), "HALT");
}

#[test]
fn stats_count_families_park_pressure_memory_and_output() {
    let src = Source::new("stats", STATS_PROGRAM);
    let text = ok(&emu(&["--stats"], &src.0));
    let block = "stats:\n  steps: 14\n  ops: alu=2 shift=1 branch=2 memory=1 swap=1 park=4 io=2 burn=1 control=0\n  \
                 peak_parked: 2\n  final_parked: 0\n  mem_touched: 1\n  output_words: 1\n";
    assert!(
        text.contains("stopped: THalt at step 15 (14 steps ran)"),
        "{text}"
    );
    assert!(text.ends_with(block), "{text}");

    let j = json(&emu(&["--stats", "--json"], &src.0));
    assert_eq!(j.num("stats.steps"), 14);
    for (family, n) in [
        ("alu", 2),
        ("shift", 1),
        ("branch", 2),
        ("memory", 1),
        ("swap", 1),
        ("park", 4),
        ("io", 2),
        ("burn", 1),
        ("control", 0),
    ] {
        assert_eq!(j.num(&format!("stats.ops.{family}")), n, "{family}");
    }
    assert_eq!(j.num("stats.peak_parked"), 2);
    assert_eq!(j.num("stats.final_parked"), 0);
    assert_eq!(j.num("stats.mem_touched"), 1);
    assert_eq!(j.num("stats.output_words"), 1);
    assert_eq!(j.num("mem.2"), 3);
    assert_eq!(j.arr("output"), &[Json::Num(7)]);
}

#[test]
fn stats_keep_the_final_park_count_and_ignore_the_stopping_step() {
    let j = json(&program("op_park.s", &["--stats", "--json"]));
    assert_eq!(j.num("stats.steps"), 3);
    assert_eq!(j.num("stats.ops.park"), 1);
    assert_eq!(j.num("stats.peak_parked"), 1);
    assert_eq!(j.num("stats.final_parked"), 1);
    assert_eq!(j.num("stats.ops.control"), 0);
}

#[test]
fn round_trip_restores_a_reversible_program() {
    let text = ok(&program("ex_loop.s", &["--round-trip"]));
    assert_eq!(
        text,
        "round-trip: forward run stops with THalt after 21 steps; backward run completes 21 steps\n\
         ok: initial machine restored\n"
    );
    let out = program("ex_loop.s", &["--round-trip", "--json", "--stats"]);
    ok(&out);
    let j = json(&out);
    assert_eq!(j.str("mode"), "round-trip");
    assert!(j.bool("ok") && j.bool("restored"));
    assert_eq!(j.str("forward.trap"), "THalt");
    assert_eq!(j.num("forward.steps"), 21);
    assert_eq!(j.str("forward.dir"), "F");
    assert_eq!(j.at("backward.trap"), &Json::Null);
    assert_eq!(j.str("backward.dir"), "B");
    assert_eq!(j.num("backward.steps"), 21);
    assert_eq!(j.get("mismatch"), &Json::Null);
    assert_eq!(j.num("stats.forward.steps"), 21);
    assert_eq!(j.num("stats.backward.steps"), 21);
    assert_eq!(j.num("stats.backward.ops.branch"), 10);
}

#[test]
fn round_trip_fails_on_a_horizon() {
    let out = program("op_in_exch.s", &["--round-trip", "--json"]);
    let (_, stderr) = failed(&out);
    assert!(stderr.is_empty(), "{stderr}");
    let j = json(&out);
    assert!(!j.bool("ok") && !j.bool("restored"));
    assert_eq!(j.str("forward.trap"), "THalt");
    assert_eq!(j.num("forward.steps"), 4);
    assert_eq!(j.str("backward.trap"), "THorizon");
    assert_eq!(j.num("backward.steps"), 1);
    assert_eq!(
        j.str("mismatch"),
        "backward run stopped with THorizon after 1 of 4 steps"
    );

    let (text, _) = failed(&program("op_out_commit.s", &["--round-trip"]));
    assert!(
        text.contains("failed: backward run stopped with THorizon after 1 of 5 steps"),
        "{text}"
    );
}

#[test]
fn round_trip_fails_at_the_step_limit() {
    let out = program("ex_loop.s", &["--round-trip", "--json", "--steps", "5"]);
    failed(&out);
    let j = json(&out);
    assert!(!j.bool("ok") && !j.bool("restored"));
    assert_eq!(j.at("forward.trap"), &Json::Null);
    assert_eq!(j.num("forward.steps"), 5);
    assert_eq!(j.get("backward"), &Json::Null);
    assert_eq!(
        j.str("mismatch"),
        "forward run reaches the step limit after 5 steps"
    );
    let (text, _) = failed(&program("ex_loop.s", &["--round-trip", "--steps", "5"]));
    assert!(text.contains("backward run not run"), "{text}");
}

const MID: &str = ".mem 4\n.pc 2\n  ADDI r1, 1\n  ADDI r2, 2\n  ADDI r3, 3\n  XORI r4, 5\n  HALT\n";

fn run_dirs(j: &Json) -> (&str, &str) {
    (j.str("forward.dir"), j.str("backward.dir"))
}

#[test]
fn round_trip_from_mid_program_returns_to_the_start_pc() {
    let src = Source::new("mid", MID);
    assert_eq!(
        ok(&emu(&["--round-trip"], &src.0)),
        "round-trip: forward run stops with THalt after 2 steps; backward run completes 2 steps\n\
         ok: initial machine restored\n"
    );
    let out = emu(&["--round-trip", "--json"], &src.0);
    ok(&out);
    let j = json(&out);
    assert!(j.bool("ok") && j.bool("restored"));
    assert_eq!(run_dirs(&j), ("F", "B"));
    assert_eq!(j.str("forward.trap"), "THalt");
    assert_eq!(j.num("forward.steps"), 2);
    assert_eq!(j.at("backward.trap"), &Json::Null);
    assert_eq!(j.num("backward.steps"), 2);

    let halt = Source::new("at-halt", &MID.replace(".pc 2", ".pc 4"));
    let j = json(&emu(&["--round-trip", "--json"], &halt.0));
    assert!(j.bool("restored"));
    assert_eq!(j.num("forward.steps"), 0);
    assert_eq!(j.num("backward.steps"), 0);
}

#[test]
fn round_trip_started_backward_labels_each_run_by_its_direction() {
    let src = Source::new("bwd", &MID.replace(".pc 2", ".pc 2\n.dir bwd"));
    let text = ok(&emu(&["--round-trip", "--stats"], &src.0));
    assert!(
        text.starts_with(
            "round-trip: backward run stops with TPc after 2 steps; forward run completes 2 steps\n\
             ok: initial machine restored\n"
        ),
        "{text}"
    );
    let (b, f) = (
        text.find("stats (backward):"),
        text.find("stats (forward):"),
    );
    assert!(b.is_some() && f.is_some() && b < f, "{text}");
    let out = emu(&["--round-trip", "--json"], &src.0);
    ok(&out);
    let j = json(&out);
    assert_eq!(run_dirs(&j), ("B", "F"));
    assert_eq!(j.str("forward.trap"), "TPc");
    assert_eq!(j.num("forward.steps"), 2);
    assert_eq!(j.at("backward.trap"), &Json::Null);
    assert_eq!(j.num("backward.steps"), 2);

    let out = program("ex_loop.s", &["--round-trip", "--json", "--backward"]);
    ok(&out);
    let j = json(&out);
    assert_eq!(run_dirs(&j), ("B", "F"));
    assert_eq!(j.num("forward.steps"), 0);
    assert_eq!(j.num("backward.steps"), 0);
    let text = ok(&program("ex_loop.s", &["--round-trip", "--backward"]));
    assert!(
        text.starts_with(
            "round-trip: backward run stops with TPc after 0 steps; forward run completes 0 steps\n"
        ),
        "{text}"
    );
}

#[test]
fn round_trip_horizons_step_limits_and_overrides_still_hold() {
    let (text, _) = failed(&program("op_burn.s", &["--round-trip"]));
    assert!(
        text.contains("failed: backward run stopped with THorizon after 1 of 3 steps"),
        "{text}"
    );
    let out = program("ex_loop.s", &["--round-trip", "--json", "--steps", "0"]);
    assert_eq!(out.status.code(), Some(1));
    let j = json(&out);
    assert_eq!(j.num("forward.steps"), 0);
    assert_eq!(j.get("backward"), &Json::Null);
    assert_eq!(
        j.str("mismatch"),
        "forward run reaches the step limit after 0 steps"
    );
    let src = Source::new("mid-overrides", MID);
    let args = [
        "--round-trip",
        "--json",
        "--reg",
        "r5=7",
        "--mem",
        "1=9",
        "--input",
        "3",
    ];
    let out = emu(&args, &src.0);
    ok(&out);
    assert!(json(&out).bool("restored"));
}

#[test]
fn trace_limit_caps_lines_and_the_run_goes_on() {
    let text = ok(&program("ex_loop.s", &["--trace", "--trace-limit", "3"]));
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].trim_start().starts_with("1 F"), "{text}");
    assert!(lines[2].trim_start().starts_with("3 F"), "{text}");
    assert_eq!(lines[3], "... (trace truncated at 3 of 22 events)");
    assert_eq!(lines[4], "stopped: THalt at step 22 (21 steps ran)");
    assert!(text.contains("regs: r2=15"));

    let full = ok(&program("ex_loop.s", &["--trace", "--trace-limit", "22"]));
    assert!(!full.contains("truncated"), "{full}");
    assert!(
        full.lines().nth(21).unwrap().ends_with("stop THalt"),
        "{full}"
    );

    let j = json(&program(
        "ex_loop.s",
        &["--trace", "--trace-limit", "2", "--json"],
    ));
    assert_eq!(j.arr("trace").len(), 2);
    assert!(j.bool("trace_truncated"));
    assert_eq!(j.num("steps"), 21);
    let first = &j.arr("trace")[0];
    assert_eq!(first.num("step"), 1);
    assert_eq!(first.num("pc"), 0);
    assert_eq!(first.str("instr"), "ADDI r1, 5");
    assert_eq!(first.arr("changes"), &[Json::Str("r1: 0 -> 5".into())]);
    assert_eq!(first.get("stop"), &Json::Null);
}

#[test]
fn trace_limit_rejects_bad_values_and_a_missing_trace() {
    rejected(
        &["--trace", "--trace-limit", "0"],
        "ex_loop.s",
        "bad trace limit `0`",
    );
    rejected(
        &["--trace", "--trace-limit", "x"],
        "ex_loop.s",
        "bad trace limit `x`",
    );
    rejected(
        &["--trace", "--trace-limit", "-1"],
        "ex_loop.s",
        "bad trace limit `-1`",
    );
    rejected(
        &["--trace-limit", "2"],
        "ex_loop.s",
        "--trace-limit needs --trace",
    );
    rejected(
        &["--trace", "--trace-limit", "2", "--trace-limit", "3"],
        "ex_loop.s",
        "--trace-limit can only be given once",
    );
    let (_, stderr) = failed(
        &Command::new(env!("CARGO_BIN_EXE_recant-emu"))
            .args(["--trace", "--trace-limit"])
            .output()
            .unwrap(),
    );
    assert!(stderr.contains("--trace-limit needs a value"), "{stderr}");
}

#[test]
fn overrides_set_registers_memory_and_input() {
    let args = [
        "--json",
        "--reg",
        "r2=0x10",
        "--reg",
        "r2=-3",
        "--reg",
        "r0=0",
        "--mem",
        "3=7",
        "--mem",
        "0x0=0xFFFF_FFFF",
    ];
    let j = json(&program("op_exch.s", &args));
    assert_eq!(j.num("regs.r1"), 3);
    assert_eq!(j.num("regs.r2"), 7);
    assert_eq!(j.num("mem.0"), -1);
    assert_eq!(j.num("mem.2"), -3);
    assert_eq!(j.num("mem.3"), 99);

    let j = json(&program(
        "op_in_exch.s",
        &[
            "--json",
            "--reg",
            "r0=0",
            "--reg",
            "r4=-2147483648",
            "--reg",
            "r5=0X10",
            "--input",
            "0x10, -1",
        ],
    ));
    assert_eq!(j.num("regs.r1"), 16);
    assert_eq!(j.num("regs.r2"), 15);
    assert_eq!(j.num("regs.r3"), -1);
    assert_eq!(j.num("regs.r4"), -2147483648);
    assert_eq!(j.num("regs.r5"), 16);

    let j = json(&program("op_in_exch.s", &["--json", "--input", ""]));
    assert_eq!(j.str("trap"), "TIn");
    assert_eq!(j.num("steps"), 0);
}

#[test]
fn overrides_apply_to_round_trip_and_debug_scripts() {
    let out = program(
        "op_exch.s",
        &["--round-trip", "--json", "--reg", "r2=-3", "--mem", "3=7"],
    );
    ok(&out);
    assert!(json(&out).bool("restored"));

    let script = Source::new("debug-script", "state\nquit\n");
    let text = ok(&program(
        "op_in_exch.s",
        &[
            "--debug",
            "--script",
            script.0.to_str().unwrap(),
            "--reg",
            "r5=-2",
            "--input",
            "9",
        ],
    ));
    assert!(text.contains("regs: r5=-2"), "{text}");
    assert!(text.contains("input: 9"), "{text}");
}

#[test]
fn overrides_reject_bad_syntax_and_out_of_range_targets() {
    rejected(&["--reg", "r0=1"], "ex_loop.s", "r0 is hardwired to 0");
    rejected(&["--reg", "R1=1"], "ex_loop.s", "is not a register");
    rejected(&["--reg", "r-1=1"], "ex_loop.s", "is not a register");
    rejected(&["--reg", "1=1"], "ex_loop.s", "is not a register");
    rejected(&["--reg", "r1"], "ex_loop.s", "expected rN=VALUE");
    for bad in ["", "-", "0x", "4294967296", "-2147483649", "+1", "1e3", "x"] {
        rejected(&["--reg", &format!("r1={bad}")], "ex_loop.s", "bad value");
    }
    rejected(&["--mem", "-1=1"], "ex_loop.s", "bad address `-1`");
    rejected(&["--input", "1,,2"], "ex_loop.s", "bad value ``");
    rejected(
        &["--input", "1", "--input", "2"],
        "ex_loop.s",
        "--input can only be given once",
    );

    let (_, stderr) = failed(&program("ex_loop.s", &["--reg", "r32=1"]));
    assert!(stderr.contains("the machine has 32 registers"), "{stderr}");
    let (_, stderr) = failed(&program("ex_loop.s", &["--mem", "4=1"]));
    assert!(stderr.contains("data memory has 4 words"), "{stderr}");
}

#[test]
fn conflicting_flags_are_rejected() {
    rejected(
        &["--debug", "--json"],
        "ex_loop.s",
        "--debug conflicts with --json",
    );
    rejected(
        &["--debug", "--stats", "--round-trip"],
        "ex_loop.s",
        "--debug conflicts with --round-trip, --stats",
    );
    rejected(
        &["--round-trip", "--check"],
        "ex_loop.s",
        "--check and --round-trip conflict",
    );
    rejected(
        &["--round-trip", "--disasm"],
        "ex_loop.s",
        "--disasm and --round-trip conflict",
    );
    rejected(
        &["--check", "--disasm"],
        "ex_loop.s",
        "--check and --disasm conflict",
    );
    rejected(
        &["--check", "--stats"],
        "ex_loop.s",
        "--check conflicts with --stats",
    );
    rejected(
        &["--disasm", "--trace"],
        "ex_loop.s",
        "--disasm conflicts with --trace",
    );
}

#[test]
fn double_dash_allows_a_file_that_starts_with_a_dash() {
    let src = Source::new("dash", "        ADDI r1, 2\n        HALT\n");
    let dir = src.0.parent().unwrap();
    let name = format!("-{}", src.0.file_name().unwrap().to_str().unwrap());
    let dashed = Source(dir.join(&name));
    fs::copy(&src.0, &dashed.0).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_recant-emu"))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap()
    };
    let text = ok(&run(&["--json", "--", &name]));
    assert_eq!(Json::parse(&text).num("regs.r1"), 2);
    let (_, stderr) = failed(&run(&["--json", &name]));
    assert!(stderr.contains("unexpected argument"), "{stderr}");
}
