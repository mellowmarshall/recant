use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

enum Mode { Idle, Add(u32), Rect { w: u32, h: u32 }, Stop }
mode: Mode
modes: [Mode; 2]
codes: [u8; 2]
tab: [u32; 4]
i: u32
x: u32
a: u32
b: u32
flag: bool
k: u32
out: u32
acc: u32

fn classify() {
  match mode {
    Mode::Idle if flag => {
      out += 1
    },
    Mode::Add(v) if v > 10 => {
      out += 2
      acc += v
    }, // large addends
    Mode::Add(v) if tab[v & 3] == 7 => {
      out += 3
    },
    Mode::Rect { w, h } if w == h => {
      out += 4
    },
    Mode::Idle | Mode::Stop if k > 0 => {
      out += 5
    },
    _ if k == 9 => {
      out += 6
    },
    _ => {
      out += 7
    },
  }
}

#[budget(erased_bits <= 0)]
fn main() {
  cant classify()
  match modes[i] {
    Mode::Add(v) if v > 10 => {
      out += 16
    },
    Mode::Add(v) => {
      acc += v
    },
    Mode::Rect { w, h } if tab[w & 3] == h => {
      out += 32
    },
    _ => {},
  }
  match codes[i] {
    0..=15 if flag => {
      out += 64
    },
    1 | 3 | 5 if k > 0 => {
      out += 128
    },
    _ => {},
  }
  match x {
    0..8 if tab[x & 3] > 0 => {
      out += 256
    },
    0..8 if k > 0 => {
      out += 512
    },
    _ if flag => {
      out += 1024
    },
    _ => {},
  }
  match a + b {
    0..=10 if k != 0 => {
      out += 2048
    },
    0..=10 if tab[a & 3] == 7 => {
      out += 4096
    },
    _ => {},
  }
}

// run: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
// run: [0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [0, 0, 0, 0, 0, 0, 0, 1, 1, 2625, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
// run: [1, 11, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [1, 0, 12, 0, 0, 0, 3, 0, 7, 0, 0, 0] -> [1, 11, 0, 0, 0, 0, 0, 0, 1, 2450, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [1, 0, 12, 0, 0, 0, 3, 0, 7, 0, 0, 0]
// run: [1, 2, 0, 1, 2, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 1, 0, 4, 0, 0, 0, 5, 0, 0, 7, 0] -> [1, 2, 0, 1, 2, 2, 1, 0, 0, 4355, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 1, 0, 4, 0, 0, 0, 5, 0, 0, 7, 0]
// run: [2, 3, 3, 0, 9, 20, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [2, 0, 1, 0, 6, 0, 0, 0, 0, 6, 0, 0] -> [2, 3, 3, 0, 9, 20, 0, 1, 0, 1124, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [2, 0, 1, 0, 6, 0, 0, 0, 0, 6, 0, 0]
// run: [3, 0, 0, 0, 3, 4, 6, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [3, 0, 0, 0, 3, 4, 6, 0, 1, 2565, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
// run: [3, 0, 0, 0, 7, 11, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 200, 0, 0, 0, 0, 1] -> [3, 0, 0, 0, 7, 11, 0, 0, 9, 261, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 200, 0, 0, 0, 0, 1]
// run: [2, 3, 4, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [3, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0] -> [2, 3, 4, 0, 0, 0, 0, 0, 2, 2695, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [3, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]
// run: [1, 1, 0, 0, 20, 30, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [1, 1, 0, 0, 20, 30, 0, 0, 9, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] m [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
"#;

const HEADER: &str = "edition \"2027\"\nenum Mode { Idle, Add(u32), Rect { w: u32, h: u32 } }\nmode: Mode\nmodes: [Mode; 2]\ntab: [u32; 4]\ni: u32\nx: u32\nflag: bool\nsecret key: u32\nk: u32\nout: u32\n";

fn check(body: &str) -> crate::support::Ran {
    let file = Temp::with(
        "runtime-match-guards-case.rc",
        &format!("{HEADER}fn main() {{ {body} }}\n"),
    );
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn runtime_match_guards_showcase_engines_and_tools() {
    let file = Temp::with("runtime-match-guards.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
        vec!["lint", path],
        vec!["mir", path, "--opt"],
        vec!["build", path, "--msize", "12"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        if args[0] == "test" {
            assert!(result.out.contains("9/9 vectors passed"), "{result:?}");
        }
    }
}

#[test]
fn runtime_match_guards_run_named_forward_and_backward_on_both_engines() {
    let file = Temp::with("runtime-match-guards-run.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let start = "1,11,0,0,0,0,0,0,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0 m 1,0,12,0,0,0,3,0,7,0,0,0";
    let end = "1,11,0,0,0,0,0,0,1,2450,11,0,0,0,0,0,0,0,0,0,0,0,0,0 m 1,0,12,0,0,0,3,0,7,0,0,0";
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut forward = vec!["run", path, "--store", start, "--engine", engine, "--named"];
            let mut backward = vec![
                "run",
                path,
                "--store",
                end,
                "--engine",
                engine,
                "--named",
                "--backward",
            ];
            if opt {
                forward.push("--opt");
                backward.push("--opt");
            }
            let ran = recant(&forward);
            assert_eq!(ran.code, Exit::Ok, "{forward:?}: {ran:?}");
            for text in ["mode = { tag: 1, p0: 11, p1: 0 }", "out = 2450", "acc = 11"] {
                assert!(ran.out.contains(text), "{forward:?}: {ran:?}");
            }
            let ran = recant(&backward);
            assert_eq!(ran.code, Exit::Ok, "{backward:?}: {ran:?}");
            for text in [
                "mode = { tag: 1, p0: 11, p1: 0 }",
                "out = 0",
                "acc = 0",
                "k = 1",
            ] {
                assert!(ran.out.contains(text), "{backward:?}: {ran:?}");
            }
        }
    }
    let set = recant(&[
        "run",
        path,
        "--named",
        "--set",
        "mode.tag=2",
        "--set",
        "mode.p0=3",
        "--set",
        "mode.p1=3",
        "--set",
        "tab[0]=0",
    ]);
    assert_eq!(set.code, Exit::Ok, "{set:?}");
    assert!(set.out.contains("out = 4"), "{set:?}");
}

#[test]
fn runtime_match_guards_accept_repeated_patterns_and_fallbacks() {
    for body in [
        "match mode { Mode::Add(v) if v > 10 => { out += 2 }, Mode::Add(v) if v > 0 => { out += 1 }, Mode::Add(v) => { out += v }, Mode::Idle => {}, Mode::Rect { .. } => {} }",
        "match mode { Mode::Idle | Mode::Add(_) if flag => { out += 1 }, _ if k > 0 => { out += 2 }, _ => {} }",
        "match modes[i] { Mode::Rect { w, h } if tab[w & 3] == h => { out += 1 }, Mode::Rect { w, h } => { out += w + h }, _ => {} }",
        "match x { 0..=15 if flag => { out += 1 }, 0..8 if k > 0 => { out += 2 }, 1 | 3 | 5 if flag => { out += 3 }, _ if flag => { out += 4 }, _ => {} }",
        "match x + k { 0..=10 if flag => { out += 1 }, 0..=10 if tab[i] == 1 => { out += 2 }, _ => { out += 3 } }",
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Ok, "{body}: {result:?}");
    }
}

#[test]
fn runtime_match_guards_report_coverage_reversibility_and_secrecy() {
    for (body, code, message) in [
        (
            "match mode { _ if flag => { out += 1 } }",
            "R-WF-030",
            "match is missing variants Idle, Add, Rect",
        ),
        (
            "match mode { Mode::Idle if flag => {}, Mode::Add(_) => {}, Mode::Rect { .. } => {} }",
            "R-WF-030",
            "match is missing variants Idle",
        ),
        (
            "match mode { Mode::Idle => {}, Mode::Idle if flag => {}, _ => {} }",
            "R-WF-030",
            "variant Idle is matched twice",
        ),
        (
            "match x { 0..=u32::MAX if flag => {} }",
            "R-WF-030",
            "scalar match is not exhaustive; add a wildcard",
        ),
        (
            "match x { 0..=15 => {}, 3 if flag => {}, _ => {} }",
            "R-WF-030",
            "scalar match patterns overlap",
        ),
        (
            "match mode { Mode::Add(v) if v > 10 => { v += 1 }, _ => {} }",
            "R-WF-026",
            "`mode.p0` is modified in the `then` branch",
        ),
        (
            "match mode { Mode::Add(v) if k > 10 => { out += 1 }, _ => { k += 1 } }",
            "R-WF-026",
            "`k` is modified in the `else` branch",
        ),
        (
            "match mode { Mode::Add(v) if tab[v & 3] > 10 => { out += 1 }, _ => { tab[0] += 1 } }",
            "R-WF-026",
            "must preserve every array and variable read by its condition",
        ),
        (
            "match modes[i] { Mode::Add(v) if v > 10 => { v += 1 }, _ => {} }",
            "R-WF-026",
            "is modified in the `then` branch",
        ),
        (
            "match modes[i] { Mode::Add(v) if k > 10 => { i += 1 }, _ => {} }",
            "R-WF-004",
            "a pattern branch must not change its array index",
        ),
        (
            "match x { 0..=15 if flag => {}, _ => { flag ^= 1 } }",
            "R-WF-026",
            "`flag` is modified in the `else` branch",
        ),
        (
            "match x + k { 0..=10 if flag => { out += 1 }, _ => { flag ^= 1 } }",
            "R-WF-026",
            "`flag` is modified in the `else` branch",
        ),
        (
            "match mode { Mode::Add(v) if key > 10 => { out += 1 }, _ => {} }",
            "R-SEC-001",
            "the guard of this match arm reads secret `key`",
        ),
        (
            "match x { 0..=15 if out => {}, _ => {} }",
            "R-WF-027",
            "condition cannot have type `u32`",
        ),
        (
            "match mode { Mode::Add(v) if => {}, _ => {} }",
            "R-SYN-001",
            "syntax",
        ),
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains(code), "{body}: {result:?}");
        assert!(text.contains(message), "{body}: {result:?}");
    }
    let legacy = Temp::with(
        "runtime-match-guards-legacy.rc",
        "enum E { Value(u32) }\nenum E e\nprocedure main match e { E::Value(x) if x < 3 => { skip } }\n",
    );
    let result = recant(&["check", legacy.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(
        format!("{}{}", result.out, result.err).contains("found `if`"),
        "{result:?}"
    );
}

#[test]
fn runtime_match_guards_stage_partial_division_and_remainder_guards() {
    let source = r#"edition "2027"
enum Mode { Idle, Add(u32), Signed(i32) }
mode: Mode
x: u32
k: u32
out: u32

#[budget(erased_bits <= 0)]
fn main() {
    match mode {
        Mode::Add(v) if 100 / v > 5 => { out += 1 },
        Mode::Add(v) if 21 % v == 1 => { out += 2 },
        Mode::Add(v) => { out += 4 },
        Mode::Signed(s) if (-100 as i32) /$ s <$ (-5 as i32) => { out += 8 },
        Mode::Signed(s) => { out += 16 },
        Mode::Idle => {},
    }
    match x {
        0..=3 if 100 / k > 5 => { out += 32 },
        _ => { out += 64 },
    }
}

// run: { mode.tag = 0, mode.p0 = 0, x = 9, k = 0 } -> { mode.tag = 0, mode.p0 = 0, x = 9, k = 0, out = 64 }
// run: { mode.tag = 1, mode.p0 = 4, x = 2, k = 5 } -> { mode.tag = 1, mode.p0 = 4, x = 2, k = 5, out = 33 }
// run: { mode.tag = 1, mode.p0 = 20, x = 9, k = 0 } -> { mode.tag = 1, mode.p0 = 20, x = 9, k = 0, out = 66 }
// run: { mode.tag = 1, mode.p0 = 25, x = 9, k = 0 } -> { mode.tag = 1, mode.p0 = 25, x = 9, k = 0, out = 68 }
// run: { mode.tag = 2, mode.p0 = 4, x = 9, k = 0 } -> { mode.tag = 2, mode.p0 = 4, x = 9, k = 0, out = 72 }
// run: { mode.tag = 2, mode.p0 = 25, x = 9, k = 0 } -> { mode.tag = 2, mode.p0 = 25, x = 9, k = 0, out = 80 }
"#;
    let file = Temp::with("runtime-match-guards-partial.rc", source);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["check", path],
    ] {
        let ran = recant(&args);
        assert_eq!(ran.code, Exit::Ok, "{args:?}: {ran:?}");
    }
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut forward = vec![
                "run",
                path,
                "--engine",
                engine,
                "--named",
                "--set",
                "mode.tag=0",
                "--set",
                "mode.p0=0",
                "--set",
                "x=9",
                "--set",
                "k=0",
            ];
            let mut backward = vec![
                "run",
                path,
                "--engine",
                engine,
                "--named",
                "--backward",
                "--set",
                "mode.tag=0",
                "--set",
                "mode.p0=0",
                "--set",
                "x=9",
                "--set",
                "k=0",
                "--set",
                "out=64",
            ];
            if opt {
                forward.push("--opt");
                backward.push("--opt");
            }
            let fwd = recant(&forward);
            assert_eq!(fwd.code, Exit::Ok, "{forward:?}: {fwd:?}");
            assert!(fwd.out.contains("out = 64"), "{forward:?}: {fwd:?}");
            let bwd = recant(&backward);
            assert_eq!(bwd.code, Exit::Ok, "{backward:?}: {bwd:?}");
            assert!(bwd.out.contains("out = 0"), "{backward:?}: {bwd:?}");
        }
    }
}
