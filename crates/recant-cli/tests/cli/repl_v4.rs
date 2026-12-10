#![doc = "`recant repl` v4 (#1617): `:state PATH`, `:drop NAME`, `:fuzz [N [SEED]]` and attributed items, through the real binary."]

use crate::repl_v2::{json, repl};
use std::io::Write;
use std::process::{Command, Stdio};

const TYPES: &str = "enum Mode { A, B }; enum Tri { Off, Wrap(u32) }; \
    struct In { y: u32 }; struct S { inner: In, p0: Tri }; struct P { x: u32, y: i8 }; \
    struct Cfg { mode: Mode, n: u32 }";

const STORE: &str = "x: u32; s8: i8; flag: bool; wide: u64; swide: i64; s: S; t: (u32, bool); \
    arr: [u32; 3]; grid: [[u32; 3]; 2]; pts: [P; 2]; mode: Mode; cfgs: [Cfg; 2]";

const SETS: &str = ":set x 7; :set s8 -3; :set flag true; :set wide 0x100000002; :set swide -5; \
    :set s.inner.y 9; :set t.0 4; :set t.1 true; :set arr[1] 6; :set grid[1][2] 8; \
    :set pts[1].x 11; :set pts[1].y -2; :set mode Mode::B; :set cfgs[0].mode Mode::B; \
    :set cfgs[0].n 5";

fn piped(flags: &[&str], stdin: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("repl")
        .args(flags)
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
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn session(extra: &str) -> String {
    repl(&[], &format!("{TYPES}; {STORE}; {SETS}; {extra}"))
}

fn tail(out: &str, n: usize) -> String {
    let lines: Vec<&str> = out.lines().collect();
    lines[lines.len() - n..]
        .iter()
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
fn repl_v4_state_path_reads_scalars_records_arrays_and_enums() {
    let paths = [
        ("x", "x = 7"),
        ("s8", "s8 = -3"),
        ("flag", "flag = true"),
        ("wide", "wide = 4294967298"),
        ("swide", "swide = -5"),
        ("s.inner.y", "s.inner.y = 9"),
        ("s.inner", "s.inner = { y: 9 }"),
        ("t.0", "t.0 = 4"),
        ("t.1", "t.1 = true"),
        ("arr", "arr = [0, 6, 0]"),
        ("arr[1]", "arr[1] = 6"),
        ("grid", "grid = [[0, 0, 0], [0, 0, 8]]"),
        ("grid[1]", "grid[1] = [0, 0, 8]"),
        ("grid[1][2]", "grid[1][2] = 8"),
        ("pts[1]", "pts[1] = { x: 11, y: -2 }"),
        ("pts[1].x", "pts[1].x = 11"),
        ("pts[1].y", "pts[1].y = -2"),
        ("mode", "mode = { tag: 1 }"),
        ("cfgs[0].mode", "cfgs[0].mode = { tag: 1 }"),
        ("cfgs[0].mode.tag", "cfgs[0].mode.tag = 1"),
        ("cfgs[0].n", "cfgs[0].n = 5"),
        ("s.p0", "s.p0 = { tag: 0, p0: 0 }"),
    ];
    let commands: Vec<String> = paths.iter().map(|(p, _)| format!(":state {p}")).collect();
    let out = session(&commands.join("; "));
    let got = tail(&out, paths.len());
    for ((path, want), line) in paths.iter().zip(got.lines()) {
        assert_eq!(line, *want, "{path}\n{out}");
    }
    let whole = session(":state");
    assert!(whole.contains("x = 7\ns8 = -3\nflag = true\n"), "{whole}");
}

#[test]
fn repl_v4_state_path_errors_are_clear() {
    let cases = [
        (":state nope", "error: `nope`: unknown variable `nope`"),
        (":state s.zz", "error: `s.zz`: unknown field `zz`"),
        (
            ":state x[0]",
            "error: `x[0]`: `x` is a u32 scalar, not an array",
        ),
        (
            ":state arr[3]",
            "error: `arr[3]`: index 3 is out of bounds for axis 0 of `arr` (length 3)",
        ),
        (
            ":state arr[0][0]",
            "error: `arr[0][0]`: `arr` has 1 dimension(s) but 2 index(es) were given",
        ),
        (":state x y", "error: :state takes one path"),
        (
            ":state $t0",
            "error: `$t0` is internal compiler scratch and cannot be inspected",
        ),
        (":state a..b", "error: `a..b`: malformed path segment ``"),
    ];
    let commands: Vec<&str> = cases.iter().map(|(c, _)| *c).collect();
    let out = session(&commands.join("; "));
    let got = tail(&out, cases.len());
    for ((cmd, want), line) in cases.iter().zip(got.lines()) {
        assert_eq!(line, *want, "{cmd}\n{out}");
    }
    assert_eq!(repl(&[], ":state x"), "error: `x`: the store is empty\n");
}

#[test]
fn repl_v4_state_path_json() {
    let out = repl(
        &["--json"],
        &format!(
            "{TYPES}; {STORE}; {SETS}; :state pts[1].x; :state grid[1]; :state nope; :state; :state x y"
        ),
    );
    json(
        &out,
        r#"
a,b,c,d,e=r[-5:]
assert a['kind']=='state' and a['ok'] and a['text']=='pts[1].x = 11\n'
assert a['path']=='pts[1].x' and a['value']=='11' and 'named' not in a
assert b['path']=='grid[1]' and b['value']=='[0, 0, 8]'
assert c['kind']=='state' and not c['ok'] and c['error']=='`nope`: unknown variable `nope`'
assert d['ok'] and d['named']['x']==7 and 'path' not in d
assert not e['ok'] and e['error']==':state takes one path'
"#,
    );
}

#[test]
fn repl_v4_drop_removes_items_and_keeps_live_values() {
    let base = "const K: u32 = 2; type W = u32; struct Q { a: u32 }; enum E { P, R }; \
        x: u32; y: u32; q: Q; arr: [u32; 2]; fn inc() { x += K }; fn other() { y += 1 }; \
        :set x 5; :set y 6; :set arr[1] 3";
    let out = repl(
        &[],
        &format!(
            "{base}; :drop other; :drop y; :drop W; :drop E; :drop q; :drop Q; :state; :items"
        ),
    );
    assert!(
        out.contains("dropped other\ndropped y\ndropped W\ndropped E\ndropped q\ndropped Q\n"),
        "{out}"
    );
    assert!(out.ends_with("x = 5\narr = [0, 3]\ndeclarations:\n  const K: u32 = 2\n  x: u32\n  arr: [u32; 2]\nitems:\n  fn inc() { x += K }\n"), "{out}");

    let out = repl(
        &[],
        &format!("{base}; :drop K; :drop x; :drop inc; :drop x; :state"),
    );
    let lines = tail(&out, 7);
    let mut it = lines.lines();
    assert!(it.next().unwrap().starts_with("error: "), "{out}");
    assert!(it.next().unwrap().starts_with("error: "), "{out}");
    assert_eq!(it.next(), Some("dropped inc"), "{out}");
    assert_eq!(it.next(), Some("dropped x"), "{out}");
    assert_eq!(
        it.collect::<Vec<_>>(),
        ["y = 6", "q = { a: 0 }", "arr = [0, 3]"],
        "{out}"
    );

    let out = repl(
        &[],
        &format!("{base}; :drop other; :drop y; :state y; :undo; :state y; :items"),
    );
    assert!(
        out.contains("dropped y\nerror: `y`: unknown variable `y`\nundone\ny = 6\n"),
        "{out}"
    );
    assert!(out.contains("  y: u32\n"), "{out}");

    let out = repl(
        &[],
        ":drop; :drop a b; :drop nope; x: u32; :drop x; :drop x",
    );
    assert_eq!(
        out,
        "error: :drop needs a definition name\nerror: :drop takes one name\n\
         error: no definition `nope`\ndefined x\ndropped x\nerror: no definition `x`\n"
    );
}

#[test]
fn repl_v4_drop_json() {
    let out = repl(
        &["--json"],
        "x: u32; y: u32; fn f() { x += 1 }; :set y 4; :drop x; :drop f; :drop x; :drop",
    );
    json(
        &out,
        r#"
a,b,c,d=r[-4:]
assert a['kind']=='drop' and not a['ok'] and a['store']['vars']=={'x':0,'y':4}
assert b['kind']=='drop' and b['ok'] and b['dropped']=='f' and b['text']=='dropped f\n'
assert c['ok'] and c['dropped']=='x' and c['store']['vars']=={'y':4}
assert not d['ok'] and d['error']==':drop needs a definition name'
"#,
    );
}

const CONTRACT: &str =
    "k: u32; out: u32; fn main() requires k < 4 ensures out == old(out) + k { out += k }";

const BUGGY: &str =
    "k: u32; out: u32; fn main() ensures out == old(out) { if k == 3 { out += 1 } }";

const ENUMS: &str = "enum Pick { Off, Low(bool, u8), High(u32, u32) }; p: Pick; out: u32; nb: u8; \
    fn main() { match p { Pick::Off => {}, Pick::Low(f, b) => { if f { out += 1 }; nb += b }, \
    Pick::High(a, c) => { out += a } } }";

#[test]
fn repl_v4_fuzz_passes_contracts_and_enum_payloads() {
    let out = repl(
        &[],
        &format!("{CONTRACT}; :set out 9; :fuzz; :fuzz 10; :fuzz 0x20 7; :state"),
    );
    let lines: Vec<&str> = out.lines().filter(|l| l.starts_with("PASS ")).collect();
    assert_eq!(lines.len(), 3, "{out}");
    assert!(
        lines[0].starts_with("PASS seed=5928218432269189121 iterations=64 checked=64"),
        "{out}"
    );
    assert!(lines[1].contains("iterations=10 checked=10"), "{out}");
    assert!(
        lines[2].starts_with("PASS seed=7 iterations=32 checked=32"),
        "{out}"
    );
    assert!(lines[0].contains("engine=mir"), "{out}");
    assert!(out.ends_with("k = 0\nout = 9\n"), "{out}");

    let out = repl(&[], &format!("{ENUMS}; :fuzz 50"));
    assert!(
        out.contains("PASS seed=5928218432269189121 iterations=50 checked=50"),
        "{out}"
    );
}

#[test]
fn repl_v4_fuzz_catches_and_shrinks_bugs_on_each_engine() {
    for flags in ["", ":engine emu; ", ":opt on; "] {
        let out = repl(
            &[],
            &format!("{BUGGY}; :set out 2; {flags}:fuzz 200; :state"),
        );
        assert!(out.contains("FAIL seed="), "{flags}\n{out}");
        assert!(out.contains("ensures"), "{flags}\n{out}");
        assert!(out.contains("shrunk start store: [3, 0]"), "{flags}\n{out}");
        assert!(
            out.contains("named_input: { k: 3, out: 0 }"),
            "{flags}\n{out}"
        );
        assert!(out.ends_with("k = 0\nout = 2\n"), "{flags}\n{out}");
    }
    let emu = repl(&[], &format!("{BUGGY}; :engine emu; :fuzz 200"));
    assert!(emu.contains("engine=emu"), "{emu}");
    let opt = repl(&[], &format!("{BUGGY}; :opt on; :fuzz 200"));
    assert!(opt.contains("opt=true"), "{opt}");
}

#[test]
fn repl_v4_fuzz_json_and_argument_errors() {
    let out = repl(
        &["--json"],
        &format!(
            "{BUGGY}; :set out 2; :fuzz 200 9; :fuzz 0; :fuzz bogus; :fuzz 1 2 3; :fuzz 1 nope"
        ),
    );
    json(
        &out,
        r#"
f=r[-5]
assert f['kind']=='fuzz' and f['ok'] and f['passed'] is False
assert f['fuzz']['passed'] is False and f['fuzz']['seed']==9 and f['fuzz']['engine']=='mir'
assert f['fuzz']['failure']['named_input']=={'k':3,'out':0}
assert f['fuzz']['failure']['shrunk_input']==[3,0]
assert f['text'].startswith('FAIL seed=9 ')
assert f['store']['vars']=={'k':0,'out':2}
assert r[-4]['error']==':fuzz iterations must be in 1..=4294967295, not `0`'
assert r[-3]['error']==':fuzz iterations must be in 1..=4294967295, not `bogus`'
assert r[-2]['error']==':fuzz takes at most iterations and seed'
assert r[-1]['error']==':fuzz seed must be an unsigned 64-bit integer, not `nope`'
assert all(x['kind']=='fuzz' and not x['ok'] for x in r[-4:])
"#,
    );
    let out = repl(&["--json"], &format!("{CONTRACT}; :fuzz 8"));
    json(
        &out,
        r#"
f=r[-1]
assert f['ok'] and f['passed'] is True and f['fuzz']['checked']==8 and f['fuzz']['failure'] is None
"#,
    );
}

const DENY: &str = "x: u32\n#[deny(thermodynamic_loss)]\nfn step() { x += 1 }\n";

#[test]
fn repl_v4_attributed_items_stay_whole_on_stdin_and_commands() {
    let tail_cmds = ":items\n:run call step()\n:fmt\n#[budget(data <= 10)] fn step() { x += 2 }\n:items\n:run call step()\n:undo\n:items\n";
    let piped_out = piped(&[], &format!("{DENY}{tail_cmds}"));
    let commands_out = repl(&[], &format!("{DENY}{tail_cmds}"));
    assert_eq!(piped_out, commands_out);
    assert!(
        piped_out.starts_with("defined x\ndefined step\ndeclarations:\n  x: u32\nitems:\n  fn step() { x += 1 }\nx: 0 -> 1 (0x00000001)\n"),
        "{piped_out}"
    );
    assert!(
        piped_out.contains("#[deny(thermodynamic_loss)]\nfn step() {"),
        "{piped_out}"
    );
    assert!(
        piped_out.contains("defined step\ndeclarations:\n  x: u32\nitems:\n  fn step() { x += 2 }\nx: 1 -> 3 (0x00000003)\nundone\n"),
        "{piped_out}"
    );
    assert!(!piped_out.contains("  \n"), "{piped_out}");
    assert!(!piped_out.contains("error"), "{piped_out}");
}

#[test]
fn repl_v4_attributed_items_save_and_orphans_are_rejected() {
    let dir = crate::support::Temp::new("repl-v4-save");
    std::fs::create_dir_all(dir.path()).unwrap();
    let file = dir.path().join("s.rc");
    let out = repl(
        &[],
        &format!(
            "{DENY}:save {}\n#[deny(thermodynamic_loss)]",
            file.display()
        ),
    );
    assert!(out.contains("saved "), "{out}");
    assert!(
        out.ends_with("error: an attribute needs an item after it\n"),
        "{out}"
    );
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(
        saved.contains("#[deny(thermodynamic_loss)]\nfn step()"),
        "{saved}"
    );
    std::fs::remove_dir_all(dir.path()).unwrap();

    let out = piped(&[], "x: u32\n#[deny(thermodynamic_loss)]\n");
    assert_eq!(
        out,
        "defined x\nerror: an attribute needs an item after it\n"
    );
    let out = repl(&[], "x: u32; #[deny(thermodynamic_loss)]; :items");
    assert_eq!(
        out,
        "defined x\nerror: an attribute needs an item after it\ndeclarations:\n  x: u32\n"
    );
    let out = piped(&[], "x: u32\n#[deny(thermodynamic_loss)]\n:items\n");
    assert_eq!(
        out,
        "defined x\nerror: an attribute needs an item after it\ndeclarations:\n  x: u32\n"
    );
    let out = repl(
        &[],
        "x: u32; #[deny(thermodynamic_loss)] fn step() { x += 1 }; :items",
    );
    assert!(out.ends_with("items:\n  fn step() { x += 1 }\n"), "{out}");
}

#[test]
fn repl_v4_fuzz_handles_hyphen_prefixed_load_directory() {
    let dir = crate::support::Temp::new("repl-v4-dash");
    let sub = dir.path().join("-dir");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(
        sub.join("bad.rc"),
        "edition \"2027\"\nk: u32\nout: u32\nfn main() requires k < 8 ensures out == old(out) {\n  if k == 3 { out += 1 }\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir.path())
        .args(["repl", "--commands", ":load -dir/bad.rc; :fuzz 200"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir.path()).unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("loaded -dir/bad.rc"), "{stdout}");
    assert!(stdout.contains("FAIL seed="), "{stdout}");
    assert!(stdout.contains("named_input: { k: 3, out: 0 }"), "{stdout}");
    assert!(!stdout.contains("takes no flag"), "{stdout}");
}

#[test]
fn repl_v4_help_lists_the_new_commands() {
    let help = repl(&[], ":help");
    for line in ["  :state [PATH]", "  :drop NAME", "  :fuzz [N [SEED]]"] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
