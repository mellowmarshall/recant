use std::process::Output;

use crate::cli_harness::{ScratchDir, emu_file, emu_program, fail_output, ok_text};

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
pub(crate) enum Json {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn parse(text: &str) -> Json {
        let mut p = Parser {
            s: text.trim_end().as_bytes(),
            i: 0,
        };
        let v = p.value();
        assert_eq!(p.i, p.s.len(), "trailing text in {text}");
        v
    }

    pub(crate) fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(members) => members
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .unwrap_or_else(|| panic!("no member `{key}` in {self:?}")),
            _ => panic!("not an object: {self:?}"),
        }
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        matches!(self, Json::Obj(m) if m.iter().any(|(k, _)| k == key))
    }

    pub(crate) fn at(&self, path: &str) -> &Json {
        path.split('.').fold(self, |v, k| v.get(k))
    }

    pub(crate) fn num(&self, path: &str) -> i64 {
        match self.at(path) {
            Json::Num(n) => *n,
            v => panic!("{path} is not a number: {v:?}"),
        }
    }

    pub(crate) fn str(&self, path: &str) -> &str {
        match self.at(path) {
            Json::Str(s) => s,
            v => panic!("{path} is not a string: {v:?}"),
        }
    }

    pub(crate) fn bool(&self, path: &str) -> bool {
        match self.at(path) {
            Json::Bool(b) => *b,
            v => panic!("{path} is not a bool: {v:?}"),
        }
    }

    pub(crate) fn arr(&self, path: &str) -> &[Json] {
        match self.at(path) {
            Json::Arr(a) => a,
            v => panic!("{path} is not an array: {v:?}"),
        }
    }
}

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

pub(crate) fn json(out: &Output) -> Json {
    let text = String::from_utf8(out.stdout.clone()).unwrap();
    assert_eq!(text.lines().count(), 1, "one JSON line: {text}");
    Json::parse(&text)
}

#[test]
fn json_run_reports_the_stop_and_the_state() {
    let out = emu_program("ex_loop.s", &["--json"]);
    ok_text(&out);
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

    let limit = emu_program("ex_loop.s", &["--json", "--steps", "5"]);
    let j = json(&limit);
    assert_eq!(j.str("status"), "running");
    assert_eq!(j.get("trap"), &Json::Null);
    assert_eq!(j.num("steps"), 5);
    assert_eq!(j.num("br"), -3);
}

#[test]
fn json_backward_run_reports_the_backward_direction() {
    let j = json(&emu_program(
        "ex_loop.s",
        &["--json", "--backward", "--trace"],
    ));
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
    let out = emu_program("ex_loop.s", &["--check", "--json"]);
    ok_text(&out);
    let j = json(&out);
    assert_eq!(j.str("mode"), "check");
    assert!(j.bool("ok"));
    assert_eq!(j.str("run.trap"), "THalt");
    assert_eq!(j.num("run.steps"), 21);
    assert_eq!(j.str("back.trap"), "TPc");
    assert_eq!(j.num("back.steps"), 21);

    let bad = emu_program("ex_loop.s", &["--check", "--json", "--backward"]);
    fail_output(&bad);
    let j = json(&bad);
    assert!(!j.bool("ok"));
    assert!(j.str("error").contains("expected 5"), "{j:?}");
}

#[test]
fn json_disasm_lists_every_word() {
    let out = emu_program("op_park.s", &["--disasm", "--json"]);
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
    let dir = ScratchDir::new("cli-v2-stats", &[("stats.s", STATS_PROGRAM)]);
    let file = dir.file("stats.s");
    let text = ok_text(&emu_file(&["--stats"], &file));
    let block = "stats:\n  steps: 14\n  ops: alu=2 shift=1 branch=2 memory=1 swap=1 park=4 io=2 burn=1 control=0\n  \
                 peak_parked: 2\n  final_parked: 0\n  mem_touched: 1\n  output_words: 1\n";
    assert!(
        text.contains("stopped: THalt at step 15 (14 steps ran)"),
        "{text}"
    );
    assert!(text.ends_with(block), "{text}");

    let j = json(&emu_file(&["--stats", "--json"], &file));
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
    let j = json(&emu_program("op_park.s", &["--stats", "--json"]));
    assert_eq!(j.num("stats.steps"), 3);
    assert_eq!(j.num("stats.ops.park"), 1);
    assert_eq!(j.num("stats.peak_parked"), 1);
    assert_eq!(j.num("stats.final_parked"), 1);
    assert_eq!(j.num("stats.ops.control"), 0);
}
