#![doc = "`--script FILE` and `--script -` on `recant debug` and `recant repl` (#1695), plus shared pure-Rust NDJSON helpers."]

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i128),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.get(key),
            _ => None,
        }
    }
    pub(crate) fn at(&self, key: &str) -> &Json {
        self.get(key)
            .unwrap_or_else(|| panic!("missing `{key}` in {self:?}"))
    }
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Json::Str(s) => s,
            _ => panic!("expected str, got {self:?}"),
        }
    }
    pub(crate) fn as_i128(&self) -> i128 {
        match *self {
            Json::Int(n) => n,
            _ => panic!("expected int, got {self:?}"),
        }
    }
    pub(crate) fn as_bool(&self) -> bool {
        match *self {
            Json::Bool(b) => b,
            _ => panic!("expected bool, got {self:?}"),
        }
    }
    pub(crate) fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(a) => a,
            _ => panic!("expected arr, got {self:?}"),
        }
    }
    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }
    pub(crate) fn ints(&self) -> Vec<i128> {
        self.as_arr().iter().map(Json::as_i128).collect()
    }
    pub(crate) fn strs(&self) -> Vec<&str> {
        self.as_arr().iter().map(Json::as_str).collect()
    }
}

impl std::ops::Index<usize> for Json {
    type Output = Json;
    fn index(&self, idx: usize) -> &Json {
        &self.as_arr()[idx]
    }
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }
    fn lit(&mut self, lit: &str, v: Json) -> Json {
        assert!(self.s[self.i..].starts_with(lit), "bad JSON literal");
        self.i += lit.len();
        v
    }
    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek().expect("unexpected EOF in JSON") {
            b'{' => self.obj(),
            b'[' => self.arr(),
            b'"' => Json::Str(self.string()),
            b't' => self.lit("true", Json::Bool(true)),
            b'f' => self.lit("false", Json::Bool(false)),
            b'n' => self.lit("null", Json::Null),
            b'-' | b'0'..=b'9' => Json::Int(self.number()),
            other => panic!("unexpected JSON byte {other:?} at {}", self.i),
        }
    }
    fn number(&mut self) -> i128 {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        let first = self.peek().expect("truncated number");
        assert!(first.is_ascii_digit(), "invalid number at {start}");
        self.i += 1;
        if first == b'0' {
            assert!(!self.peek().is_some_and(|c| c.is_ascii_digit()));
        } else {
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let s = &self.s[start..self.i];
        s.parse::<i128>().unwrap_or_else(|e| panic!("{s}: {e}"))
    }
    fn string(&mut self) -> String {
        assert_eq!(self.peek(), Some(b'"'));
        self.i += 1;
        let b = self.s.as_bytes();
        let mut out = String::new();
        while self.i < b.len() {
            let c = b[self.i];
            self.i += 1;
            if c == b'"' {
                return out;
            }
            assert!(c >= 0x20, "unescaped control byte {c}");
            if c == b'\\' {
                let esc = self.peek().expect("truncated escape");
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'u' => {
                        assert!(self.i + 4 <= b.len(), "truncated \\u escape");
                        let hex = std::str::from_utf8(&b[self.i..self.i + 4]).expect("hex");
                        self.i += 4;
                        let code = u32::from_str_radix(hex, 16).expect("unicode");
                        out.push(char::from_u32(code).expect("scalar"));
                    }
                    other => panic!("invalid JSON escape \\{}", other as char),
                }
            } else if c < 0x80 {
                out.push(c as char);
            } else {
                let ch = self.s[self.i - 1..].chars().next().expect("char");
                out.push(ch);
                self.i += ch.len_utf8() - 1;
            }
        }
        panic!("unterminated JSON string")
    }
    fn arr(&mut self) -> Json {
        self.i += 1;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Json::Arr(out);
        }
        loop {
            out.push(self.value());
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Json::Arr(out);
                }
                other => panic!("expected `,` or `]`, got {other:?}"),
            }
        }
    }
    fn obj(&mut self) -> Json {
        self.i += 1;
        let mut out = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Json::Obj(out);
        }
        loop {
            self.skip_ws();
            let k = self.string();
            self.skip_ws();
            assert_eq!(self.peek(), Some(b':'));
            self.i += 1;
            let v = self.value();
            out.insert(k, v);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Json::Obj(out);
                }
                other => panic!("expected `,` or `}}`, got {other:?}"),
            }
        }
    }
}

pub(crate) fn parse_json(text: &str) -> Json {
    let mut p = Parser { s: text, i: 0 };
    let out = p.value();
    p.skip_ws();
    assert_eq!(p.i, p.s.len(), "trailing JSON in {text}");
    out
}

pub(crate) fn ndjson(output: &str) -> Vec<Json> {
    let rows: Vec<Json> = output.lines().map(parse_json).collect();
    assert!(!rows.is_empty(), "empty NDJSON output");
    assert_eq!(rows[0].at("event").as_str(), "start", "{rows:?}");
    rows
}

const PROGRAM: &str = "x\nprocedure main\n x += 2;\n x += 3;\n x += 4\n";
const NAMED: &str = "edition \"2027\"\nx: u32\nfn main() {\n    x += 1;\n    x += 2;\n}\n";
const DEBUG_SCRIPT: &str =
    "# walk two steps\nstep\n\n   \n\tstep\t\n  # then leave\nstatus\nquit\nstep\n";
const REPL_SCRIPT: &str = "// a counter\nx: u32\n\nfn bump() {\n    x += 3;\n}\n:run cant bump()\n:store\n:quit\n:store\n";
const REPL_OUT: &str = "defined x\ndefined bump\nx: 0 -> 3 (0x00000003)\nx = 3 (0x00000003)\nbye\n";

pub(crate) fn piped(args: &[&str], input: &[u8]) -> (Option<i32>, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn path_of(f: &Temp) -> &str {
    f.path().to_str().unwrap()
}

fn usage(args: &[&str], message: &str) {
    let r = recant(args);
    assert_eq!(r.code, Exit::Usage, "{args:?} {r:?}");
    assert!(
        r.out.is_empty() && r.err.contains(message),
        "{args:?} {r:?}"
    );
}

fn check_debug_script_json(out: &str) {
    let r = ndjson(out);
    let cmds: Vec<&str> = r[1..].iter().map(|j| j.at("command").as_str()).collect();
    assert_eq!(cmds, ["step", "step", "status", "quit"], "{r:?}");
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()), "{r:?}");
    let steps: Vec<i128> = r.iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(steps, [0, 1, 2, 2, 2], "{r:?}");
    assert_eq!(r[2].at("vars").at("x").as_i128(), 5);
    assert_eq!(r[4].at("output").as_str(), "bye\n");
}

#[test]
fn script_flag_debug_file_skips_blanks_and_comments_and_stops_at_quit() {
    let file = Temp::with("script-debug.rc", PROGRAM);
    let script = Temp::with("script-debug.txt", DEBUG_SCRIPT);
    let (path, sp) = (path_of(&file), path_of(&script));
    let r = recant(&["debug", path, "--json", "--script", sp]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    check_debug_script_json(&r.out);
    let text = recant(&["debug", path, "--script", sp]);
    assert_eq!((text.code, text.err.as_str()), (Exit::Ok, ""), "{text:?}");
    assert!(text.out.ends_with("bye\n") && !text.out.contains("debug> "));
    let same = recant(&["debug", path, "--commands", "step; step; status; quit"]);
    assert_eq!(text.out, same.out);
    let crlf = Temp::with("script-debug-crlf.txt", "step\r\n\r\nquit\r\n");
    let r = recant(&["debug", path, "--script", path_of(&crlf)]);
    let exp = recant(&["debug", path, "--commands", "step; quit"]);
    assert_eq!((r.code, r.out), (Exit::Ok, exp.out));
}

#[test]
fn script_flag_debug_named_decodes_globals() {
    let file = Temp::with("script-debug-named.rc", NAMED);
    let script = Temp::with("script-debug-named.txt", "step\n\nstep\nquit\n");
    let (path, sp) = (path_of(&file), path_of(&script));
    let r = recant(&["debug", path, "--named", "--json", "--script", sp]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let xs: Vec<i128> = ndjson(&r.out)
        .iter()
        .map(|j| j.at("named").at("x").as_i128())
        .collect();
    assert_eq!(xs, [0, 1, 3, 3]);
    let text = recant(&["debug", path, "--named", "--script", sp]);
    let same = recant(&["debug", path, "--named", "--commands", "step; step; quit"]);
    assert_eq!((text.code, &text.out), (Exit::Ok, &same.out));
    assert!(text.out.contains("x = 3\n"), "{text:?}");
}

#[test]
fn script_flag_debug_reads_stdin_for_dash() {
    let file = Temp::with("script-debug-stdin.rc", PROGRAM);
    let path = path_of(&file);
    let (code, out, err) = piped(
        &["debug", path, "--json", "--script", "-"],
        DEBUG_SCRIPT.as_bytes(),
    );
    assert_eq!((code, err.as_str()), (Some(Exit::Ok as i32), ""), "{out}");
    check_debug_script_json(&out);
    let (code, out, err) = piped(&["debug", path, "--script", "-"], b"step\n\xff\n");
    assert_eq!(code, Some(Exit::Io as i32), "{err}");
    assert!(out.is_empty() && err.contains("stdin: "), "{out}{err}");
}

#[test]
fn script_flag_debug_rejects_missing_files_and_bad_usage() {
    let file = Temp::with("script-debug-usage.rc", PROGRAM);
    let path = path_of(&file);
    for flags in [&["--json"][..], &[]] {
        let mut args = vec!["debug", path, "--script", "missing-debug-script.txt"];
        args.extend_from_slice(flags);
        let r = recant(&args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");
        assert!(r.err.contains("missing-debug-script.txt: "), "{r:?}");
    }
    usage(
        &["debug", path, "--script", "a", "--commands", "step"],
        "--script and --commands cannot be combined",
    );
    usage(&["debug", path, "--script", ""], "--script needs a file");
    usage(
        &["debug", path, "--script", "a", "--script", "b"],
        "--script is given twice",
    );
    usage(&["debug", path, "--script"], "--script needs a value");
}

#[test]
fn script_flag_repl_file_runs_multiline_definitions_and_stops_at_quit() {
    let script = Temp::with("script-repl.txt", REPL_SCRIPT);
    let sp = path_of(&script);
    let r = recant(&["repl", "--script", sp]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(r.out, REPL_OUT);
    let r = recant(&["repl", "--json", "--script", sp]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let rows = ndjson(&r.out);
    let kinds: Vec<&str> = rows[1..].iter().map(|j| j.at("kind").as_str()).collect();
    assert_eq!(kinds, ["define", "define", "run", "store", "quit"]);
    assert!(rows[1..].iter().all(|j| j.at("ok").as_bool()));
    assert!(rows[0].at("loaded").is_null());
    let inp = rows[2].at("input").as_str();
    assert!(inp.starts_with("fn bump() {") && inp.ends_with('}'));
    assert_eq!(rows[3].at("store").at("vars").at("x").as_i128(), 3);
}

#[test]
fn script_flag_repl_runs_after_load() {
    let file = Temp::with(
        "script-repl-load.rc",
        "edition \"2027\"\ncount: u32\nfn main() {\n    count += 4;\n}\n",
    );
    let script = Temp::with("script-repl-load.txt", ":run\n\n:store\n:q\n");
    let (path, sp) = (path_of(&file), path_of(&script));
    let r = recant(&["repl", "--load", path, "--script", sp]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let want = "count: 0 -> 4 (0x00000004)\ncount = 4 (0x00000004)\nbye\n";
    assert_eq!(r.out, want);
    let r = recant(&["repl", "--load", path, "--json", "--script", sp]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let rows = ndjson(&r.out);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].at("loaded").as_str(), path);
    assert_eq!(rows[1].at("store").at("vars").at("count").as_i128(), 4);
}

#[test]
fn script_flag_repl_reads_stdin_for_dash() {
    let (code, out, err) = piped(&["repl", "--script", "-"], REPL_SCRIPT.as_bytes());
    assert_eq!((code, err.as_str()), (Some(Exit::Ok as i32), ""), "{out}");
    assert_eq!(out, REPL_OUT);
    let (code, out, err) = piped(&["repl", "--json", "--script", "-"], b":store\n\xff\n");
    assert_eq!(code, Some(Exit::Io as i32), "{err}");
    assert!(out.is_empty() && err.contains("stdin: "), "{out}{err}");
}

#[test]
fn script_flag_repl_rejects_missing_files_and_bad_usage() {
    for flags in [&["--json"][..], &[]] {
        let mut args = vec!["repl", "--script", "missing-repl-script.txt"];
        args.extend_from_slice(flags);
        let r = recant(&args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");
        assert!(r.err.contains("missing-repl-script.txt: "), "{r:?}");
    }
    usage(
        &["repl", "--script", "a", "--commands", ":q"],
        "--script and --commands cannot be combined",
    );
    usage(&["repl", "--script", ""], "--script needs a file");
    usage(
        &["repl", "--script", "a", "--script", "b"],
        "`--script` is given twice",
    );
    usage(&["repl", "--script"], "`--script` needs a value");
    usage(&["run", "x.rc", "--script", "a"], "--script");
}

#[test]
fn script_flag_is_in_help_man_and_completions_as_a_file_flag() {
    let help = recant(&["--help"]);
    let man = recant(&["man", "recant"]);
    assert_eq!((help.code, man.code), (Exit::Ok, Exit::Ok));
    for needle in [
        "[--script FILE | --commands CMDS] [--json] [--named]",
        "recant repl [--load FILE.rc] [--script FILE | --commands \"LINE; ...\"]",
        "--script FILE reads one command",
        "Reads --script FILE (`-` is stdin), --commands",
    ] {
        assert!(help.out.contains(needle), "help has no `{needle}`");
    }
    assert!(man.out.contains(
        ".BI \\-\\-script \" VALUE\"\nRead debugger or REPL commands from FILE, or \\- for stdin\n"
    ));
    let shell = |name: &str| recant(&["completions", name]).out;
    let (bash, zsh, fish) = (shell("bash"), shell("zsh"), shell("fish"));
    for cmd in ["debug", "repl"] {
        let block = bash
            .split(&format!("\n    {cmd})\n"))
            .nth(1)
            .and_then(|r| r.split("\n    esac\n").next())
            .unwrap();
        let val = block.split("--script)").nth(1).unwrap();
        assert!(val.split(";;").next().unwrap().contains("compgen -f --"));
        let line = zsh
            .split(&format!("\n        {cmd})\n"))
            .nth(1)
            .and_then(|r| r.lines().find(|l| l.contains("'--script[")))
            .unwrap();
        assert!(line.trim_end_matches(" \\").ends_with(":value:_files'"));
        let fl = fish
            .lines()
            .find(|l| {
                l.contains(&format!("__fish_seen_subcommand_from {cmd}'"))
                    && l.contains(" -l script ")
            })
            .unwrap();
        assert!(fl.contains(" -r ") && !fl.contains(" -x "));
    }
}
