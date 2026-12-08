//! `recant repl` v2 (#1399): typed `:set`, decoded `:state`, `:save`, `:fmt`,
//! `:opt` and `:lint`, through the real binary.

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const DEFS: &str = "struct Point { x: i32, y: i32 }; struct Inner { y: u16 }; \
    struct Outer { a: u8, inner: Inner }; x: u32; s8: i8; flag: bool; wide: u64; swide: i64; \
    s: Outer; t: (u32, i64); grid: [[u32; 3]; 2]; pts: [Point; 2]; arr: [u32; 2]";

const SETS: &str = ":set wide 0x123456789abcdef0; :set swide = -3; :set s8 -128; :set flag true; \
    :set s.inner.y 9; :set t.1 -5; :set grid[1][2] 5; :set pts[1].x -7; :set m[1] 4; :set x 5";

const STATE: &str = "x = 5
s8 = -128
flag = true
wide = 1311768467463790320
swide = -3
s = { a: 0, inner: { y: 9 } }
t = (0, -5)
grid = [[0, 4, 0], [0, 0, 5]]
pts = [{ x: 0, y: 0 }, { x: -7, y: 0 }]
arr = [0, 0]
";

fn repl(flags: &[&str], commands: &str) -> String {
    let r = recant(&[vec!["repl", "--commands", commands], flags.to_vec()].concat());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    r.out
}

fn json(output: &str, assertions: &str) {
    let code = format!(
        "import json,sys\nr=[json.loads(line) for line in sys.stdin]\nassert r[0]['event']=='start'\n{assertions}\n"
    );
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
        .write_all(output.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{output}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn repl_v2_typed_set_and_state_decode_every_shape() {
    let out = repl(
        &[],
        &format!(
            ":state; {DEFS}; {SETS}; :set s.a 256; :set flag maybe; :set nope 1; \
             :set grid[2][0] 1; :set pts[2].x 1; :set grid[1][3] 1; :state"
        ),
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "the store is empty", "{out}");
    assert_eq!(
        lines[14..24],
        [
            "wide = 1311768467463790320",
            "swide = -3",
            "s8 = -128",
            "flag = true",
            "s.inner.y = 9",
            "t.1 = -5",
            "grid[1][2] = 5 (0x00000005)",
            "pts[1].x = -7",
            "grid[1] = 4 (0x00000004)",
            "x = 5 (0x00000005)",
        ],
        "{out}"
    );
    assert!(
        lines[24..30].iter().all(|l| l.starts_with("error: ")),
        "{out}"
    );
    assert!(lines[24].contains("out of range for u8"), "{out}");
    assert!(lines[25].contains("not a bool"), "{out}");
    assert!(lines[26].contains("unknown variable `nope`"), "{out}");
    assert!(lines[27].contains("out of bounds"), "{out}");
    assert!(out.ends_with(STATE), "{out}");
}

#[test]
fn repl_v2_typed_set_runs_backs_and_undoes() {
    let out = repl(
        &[],
        &format!(
            "{DEFS}; {SETS}; :run wide += 1; :run swide -= 2; :run t.1 += 1; :state; \
             :back; :back; :back; :state; :set swide -0x8000000000000000; :set wide 18446744073709551615; \
             :state; :undo; :undo; :state; :set flag false; :state; :undo; :state"
        ),
    );
    let after = STATE
        .replace("1311768467463790320", "1311768467463790321")
        .replace("swide = -3", "swide = -5")
        .replace("t = (0, -5)", "t = (0, -4)");
    let extreme = STATE
        .replace("1311768467463790320", "18446744073709551615")
        .replace("swide = -3", "swide = -9223372036854775808");
    let off = STATE.replace("flag = true", "flag = false");
    let (_, reversed) = out.split_once(&after).expect(&out);
    let tail = format!(
        "{STATE}swide = -9223372036854775808\nwide = 18446744073709551615\n{extreme}undone\nundone\n{STATE}flag = false\n{off}undone\n{STATE}"
    );
    assert!(reversed.ends_with(&tail), "{out}");
    assert_eq!(reversed.lines().count(), 3 + tail.lines().count(), "{out}");
}

#[test]
fn repl_v2_json_state_set_and_tools_are_structured() {
    let out = repl(
        &["--json"],
        &format!(
            ":state; {DEFS}; :set wide 0x123456789abcdef0; :set s8 -1; :set flag true; \
             :set pts[1].y -2; :set grid[0][1] 3; :set s.a 999; :state; :undo; :state; \
             :opt; :opt on; :opt maybe; :fmt; :lint"
        ),
    );
    json(
        &out,
        r#"
assert r[1]['kind']=='state' and r[1]['ok'] and r[1]['named']=={}
sets=r[15:21]
assert [j['kind'] for j in sets]==['set']*6
assert [j['ok'] for j in sets]==[True]*5+[False]
assert sets[0]['store']['vars']['wide.lo']==0x9abcdef0 and sets[0]['store']['vars']['wide.hi']==0x12345678
assert 'out of range for u8' in sets[5]['error']
assert sets[5]['store']==sets[4]['store']
n=r[21]['named']
assert r[21]['kind']=='state' and n['wide']==0x123456789abcdef0 and n['s8']==-1 and n['flag'] is True
assert n['pts']==[{'x':0,'y':0},{'x':0,'y':-2}] and n['grid']==[[0,3,0],[0,0,0]]
assert n['s']=={'a':0,'inner':{'y':0}} and n['t']==[0,0]
assert r[23]['named']['grid']==[[0,0,0],[0,0,0]] and r[23]['named']['pts'][1]['y']==-2
assert [(j['kind'],j['ok'],j.get('opt')) for j in r[24:27]]==[('opt',True,False),('opt',True,True),('opt',False,None)]
assert r[27]['kind']=='fmt' and r[27]['source'].startswith('edition "2027"\n') and r[27]['source']==r[27]['text']
assert r[28]['kind']=='lint' and r[28]['ok'] and r[28]['lints']==[] and r[28]['text']=='no lints\n'
"#,
    );
}

#[test]
fn repl_v2_save_writes_a_file_that_checks_formats_and_runs() {
    let dir = Temp::new("repl-v2-save");
    std::fs::create_dir_all(dir.path()).unwrap();
    let file = dir.path().join("session.rc");
    let path = file.to_str().unwrap();
    let missing = dir.path().join("no/such/dir/x.rc");
    let out = repl(
        &[],
        &format!(
            "struct Point {{ x: u32, y: u32 }}; const STEP: u32 = 3; total: u64; p: Point; \
             fn bump() {{ p.x += STEP }}; fn main() {{ cant bump(); total += 5 }}; \
             :save; :save {}; :items; :save {path}; :fmt",
            missing.to_str().unwrap()
        ),
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[6], "error: :save needs a file", "{out}");
    assert!(
        lines[7].starts_with("error: ") && !missing.exists(),
        "{out}"
    );
    assert!(out.contains(&format!("saved {path}\n")), "{out}");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(out.ends_with(&saved), "{out}");
    assert!(saved.starts_with("edition \"2027\"\n"), "{saved}");
    assert_eq!(recant(&["check", path]).code, Exit::Ok);
    let fmt = recant(&["fmt", "--check", path]);
    assert_eq!(fmt.code, Exit::Ok, "{fmt:?}");
    let formatted = recant(&["fmt", path]);
    assert_eq!(formatted.out, saved);
    let run = recant(&["run", path, "--named"]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert!(
        run.out.contains("total = 5\np = { x: 3, y: 0 }\n"),
        "{run:?}"
    );
    let empty = dir.path().join("empty.rc");
    let empty_path = empty.to_str().unwrap();
    assert_eq!(
        repl(&[], &format!(":save {empty_path}")),
        format!("saved {empty_path}\n")
    );
    assert_eq!(recant(&["check", empty_path]).code, Exit::Ok);
    assert_eq!(recant(&["fmt", "--check", empty_path]).code, Exit::Ok);
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 2, "{leftovers:?}");
    let keep_tmp = dir.path().join(".session.rc.tmp");
    std::fs::write(&keep_tmp, b"keep\n").unwrap();
    assert_eq!(
        repl(&[], &format!("x: u32; :save {path}")),
        format!("defined x\nsaved {path}\n")
    );
    assert_eq!(std::fs::read(&keep_tmp).unwrap(), b"keep\n");
    let sub = dir.path().join("sub");
    let other = dir.path().join("other");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        sub.join("lib.rc"),
        "edition \"2027\"\nfn inc(x: &mut u32) { x += 1 }\nfn main() {}\n",
    )
    .unwrap();
    let main_rc = sub.join("a.rc");
    std::fs::write(
        &main_rc,
        "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() { cant lib::inc(&mut x) }\n",
    )
    .unwrap();
    let bad_dst = other.join("moved.rc");
    let good_dst = sub.join("copied.rc");
    let moved = repl(
        &[],
        &format!(
            ":load {}; :save {}; :save {}",
            main_rc.to_str().unwrap(),
            bad_dst.to_str().unwrap(),
            good_dst.to_str().unwrap()
        ),
    );
    assert!(moved.contains("error: ") && !bad_dst.exists(), "{moved}");
    assert!(
        moved.contains(&format!("saved {}\n", good_dst.display())),
        "{moved}"
    );
    assert_eq!(
        recant(&["check", good_dst.to_str().unwrap()]).code,
        Exit::Ok
    );
    let partial_set = repl(
        &[],
        "struct Pt { x: u32, y: u32 }; grid: [[u32; 3]; 2]; pts: [Pt; 2]; \
         :set grid[1] 4; :set pts[1] 3; :state",
    );
    assert!(
        partial_set.contains("error: `grid[1]`:")
            && partial_set.contains("error: `pts[1]`:")
            && partial_set.contains("grid = [[0, 0, 0], [0, 0, 0]]\n")
            && partial_set.contains("pts = [{ x: 0, y: 0 }, { x: 0, y: 0 }]\n"),
        "{partial_set}"
    );
    let _ = std::fs::remove_dir_all(dir.path());
}

#[test]
fn repl_v2_opt_toggles_mir_and_run_live() {
    let out = repl(
        &[],
        "x: u32; fn main() { x += 3; x += 4 }; :opt; :mir; :opt on; :opt; :mir; :run; :opt foo; \
         :opt; :back; :opt off; :mir; :opt on extra",
    );
    let sections: Vec<&str> = out.split("opt is ").collect();
    assert!(sections[1].starts_with("off\n"), "{out}");
    assert!(
        sections[1].contains("+= 3") && sections[1].contains("+= 4"),
        "{out}"
    );
    assert!(sections[2].starts_with("on\n") && sections[3].starts_with("on\n"));
    assert!(
        sections[3].contains("+= 7") && !sections[3].contains("+= 3"),
        "{out}"
    );
    assert!(
        sections[3].contains("x: 0 -> 7 (0x00000007)\nerror: :opt takes on or off, not `foo`\n")
    );
    assert!(
        sections[4].starts_with("on\nx: 7 -> 0 (0x00000000)\n"),
        "{out}"
    );
    assert!(
        sections[5].starts_with("off\n") && sections[5].contains("+= 4"),
        "{out}"
    );
    assert!(
        out.ends_with("error: :opt takes on or off, not `on extra`\n"),
        "{out}"
    );
    json(
        &repl(&["--json", "--opt"], ":opt; :opt off; :opt"),
        "assert r[0]['opt'] is True\nassert [j['opt'] for j in r[1:]]==[True,False,False]",
    );
}

#[test]
fn repl_v2_lint_reports_findings_and_clean_sessions() {
    let commands = "x: u32; const fn f(n: u32) -> u32 { let mut a = n; a }; const K: u32 = f(2); \
         fn main() { x += K; x rotl= 32 as u32 }; :lint; \
         const fn f(n: u32) -> u32 { let a = n; a }; fn main() { x += K }; :lint";
    let out = repl(&[], commands);
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[4].starts_with("LINT-009 unused-const-mut: "), "{out}");
    assert!(lines[5].starts_with("LINT-010 redundant-rotate: "), "{out}");
    assert_eq!(
        lines[6..],
        ["defined f", "defined main", "no lints"],
        "{out}"
    );
    json(
        &repl(&["--json"], commands),
        r#"
l=r[5]
assert l['kind']=='lint' and l['ok']
assert [(i['code'],i['name']) for i in l['lints']]==[('LINT-009','unused-const-mut'),('LINT-010','redundant-rotate')]
assert r[8]['kind']=='lint' and r[8]['lints']==[]
"#,
    );
    let help = repl(&[], ":help");
    for cmd in [":state", ":save FILE.rc", ":fmt", ":opt [on|off]", ":lint"] {
        assert!(help.contains(cmd), "{help}");
    }
}

const KINDS: &str = "struct Point { x: u32, y: u32 }; enum Color { Red, Green }; x: u16; \
    a: [u32; 4]; p: Point";

#[test]
fn repl_v2_type_reports_constants_and_store_variables() {
    let out = repl(
        &[],
        &format!(
            "{KINDS}; :type 1145258561; :t 5 as u8; :type -3 as i64; :type [1, 0]; \
             :type [[1, 2], [3, 4]]; :type (1 as u16).to_le_bytes(); \
             :type u32::from_le_bytes([1, 2, 3, 4]); :type (1 as u8, 2); \
             :type Point {{ x: 1, y: 2 }}; :type Color::Green; :t x; :t a; :t p; :t nope; :type"
        ),
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[5..19],
        [
            "u32 = 1145258561",
            "u8 = 5",
            "i64 = -3",
            "[u32; 2] = [1, 0]",
            "[[u32; 2]; 2] = [[1, 2], [3, 4]]",
            "[u8; 2] = [1, 0]",
            "u32 = 67305985",
            "(u8, u32) = (1, 2)",
            "Point = Point { x: 1, y: 2 }",
            "Color = Color::Green",
            "x: u16",
            "a: [u32; 4]",
            "p: Point",
            "error: R-WF-017 invalid-const: `nope` is not a declared const",
        ],
        "{out}"
    );
    assert!(
        out.ends_with("error: :type needs an expression or variable\n"),
        "{out}"
    );
    json(
        &repl(
            &["--json"],
            &format!(
                "{KINDS}; secret k: u32; :t (1 as u16).to_le_bytes(); :t p; :t k; \
                 :t [1 as u8, 2, 3]; :t [1 as u8; 4]; :t [300 as u8]; :t [1, 2 as u16]; \
                 :t [[1, 2], [3 as u8, 4]]; :t [1 as u8, 2 as u16]; :t; :t nope"
            ),
        ),
        r#"
t=r[7]
assert t['kind']=='type' and t['ok'] and t['type']=='[u8; 2]' and t['value']=='[1, 0]'
v=r[8]
assert v['kind']=='type' and v['type']=='Point' and 'value' not in v and v['text']=='p: Point\n'
sk=r[9]
assert sk['kind']=='type' and sk['ok'] and sk['type']=='secret u32' and 'value' not in sk and sk['text']=='k: secret u32\n'
assert (r[10]['type'], r[10]['value']) == ('[u8; 3]', '[1, 2, 3]')
assert (r[11]['type'], r[11]['value']) == ('[u8; 4]', '[1, 1, 1, 1]')
assert (r[12]['type'], r[12]['value']) == ('[u8; 1]', '[44]')
assert (r[13]['type'], r[13]['value']) == ('[u16; 2]', '[1, 2]')
assert (r[14]['type'], r[14]['value']) == ('[[u8; 2]; 2]', '[[1, 2], [3, 4]]')
assert [(j['kind'],j['ok']) for j in r[15:]]==[('type',False),('type',False),('type',False)]
"#,
    );
}

#[test]
fn repl_v2_asm_prints_pisa_t_with_layout_summary() {
    let session = "x: u32; a: [u32; 2]; fn main() { x += 3; x += 4; a[1] += x }";
    let out = repl(&[], &format!("{session}; :asm; :opt on; :asm; :asm extra"));
    let parts: Vec<&str> = out.split("; PISA-T: ").collect();
    assert_eq!(parts.len(), 3, "{out}");
    for part in &parts[1..] {
        assert!(part.contains("main_halt: HALT"), "{out}");
        assert!(part.contains(".mem "), "{out}");
    }
    let adds = |s: &str| s.lines().filter(|l| l.trim().starts_with("ADDI")).count();
    assert!(adds(parts[2]) < adds(parts[1]), "{out}");
    assert!(out.ends_with("error: :asm takes no argument\n"), "{out}");
    json(
        &repl(&["--json"], &format!("{session}; :asm; :opt on; :asm")),
        r#"
plain,opt=r[4],r[6]
for j in (plain,opt):
    assert j['kind']=='asm' and j['ok'] and j['text'].startswith('; PISA-T: ')
    assert j['text'].splitlines()[0]=='; PISA-T: %d code words, %d ancillas, %d spills'%(j['code_words'],j['ancillas'],j['spills'])
    assert j['code_words']>1 and j['ancillas']>=0 and j['spills']==0
assert opt['code_words']<plain['code_words']
"#,
    );
}

#[test]
fn repl_v2_emu_engine_runs_backs_undoes_and_limits() {
    let session = "x: u32; a: [u32; 4]; fn main() { x += 5; a[2] += x; a[0] ^= 9 }";
    let script = format!(
        "{session}; :engine; :run; :store; :back; :store; :run a[3] += 7; :undo; :store; \
         :engine mir; :run; :engine emu; :back; :engine; :engine riscv; :engine"
    );
    let mir = repl(&[], &script.replacen(":engine;", ":engine emu;", 1));
    let emu = repl(&["--engine", "emu"], &script);
    let run = "x: 0 -> 5 (0x00000005)\na[0]: 0 -> 9 (0x00000009)\na[2]: 0 -> 5 (0x00000005)\n";
    let back = "x: 5 -> 0 (0x00000000)\na[0]: 9 -> 0 (0x00000000)\na[2]: 5 -> 0 (0x00000000)\n";
    let stored =
        "x = 5 (0x00000005)\na = [9, 0, 5, 0]\n  a[0] = 9 (0x00000009)\n  a[2] = 5 (0x00000005)\n";
    let empty = "x = 0 (0x00000000)\na = [0, 0, 0, 0]\n";
    let expected = format!(
        "defined x\ndefined a\ndefined main\nengine: emu\n{run}{stored}{back}{empty}\
         a[3]: 0 -> 7 (0x00000007)\nundone\n{empty}engine: mir\n{run}engine: emu\n{back}\
         engine: emu\nerror: :engine expects mir or emu\nengine: emu\n"
    );
    assert_eq!(emu, expected);
    assert_eq!(mir, expected);
    let limited = repl(
        &["--engine", "emu", "--steps", "4", "--budget", "100"],
        "x: u32; :set x 2; fn main() { for i in 0..50 { x += 1 } }; :run; :store; \
         :engine mir; :run",
    );
    assert!(
        limited.contains("error: limit 4 steps: the store is unchanged\nx = 2 (0x00000002)\n"),
        "{limited}"
    );
    assert!(limited.ends_with("x: 2 -> 52 (0x00000034)\n"), "{limited}");
    json(
        &repl(
            &["--json", "--engine", "emu", "--steps", "0x40"],
            "x: u32; :run x += 2; :engine; :engine mir; :engine",
        ),
        r#"
assert r[0]['engine']=='emu' and r[0]['steps']==64 and r[0]['fuel']>0 and 'budget' in r[0]
assert r[2]['kind']=='run' and r[2]['store']['vars']['x']==2
assert [(j['kind'],j['engine']) for j in r[3:]]==[('engine','emu'),('engine','mir'),('engine','mir')]
"#,
    );
    json(
        &repl(&["--json"], ":engine"),
        "assert r[0]['engine']=='mir' and r[0]['steps']==1000000",
    );
    for (flags, why) in [
        (
            vec!["--engine", "riscv"],
            "--engine: unknown engine `riscv`",
        ),
        (vec!["--steps", "many"], "--steps: "),
    ] {
        let r = recant(&[vec!["repl", "--commands", ":quit"], flags].concat());
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.err.contains(why), "{r:?}");
    }
}

#[test]
fn repl_v2_roundtrip_checks_reversibility_on_both_engines() {
    let session = "x: u32; a: [u32; 2]; :set x 4; fn main() { a[1] += x; x += 3 }";
    for engine in ["mir", "emu"] {
        for opt in ["off", "on"] {
            let out = repl(
                &[],
                &format!(
                    "{session}; :engine {engine}; :opt {opt}; :roundtrip; :rt burn x; \
                     :rt x += 1; :rt nope += 1; :store"
                ),
            );
            let unit = if engine == "mir" {
                "steps"
            } else {
                "instructions"
            };
            let pass = format!("roundtrip PASS ({engine}, forward ");
            let lines: Vec<&str> = out.lines().collect();
            assert!(lines[6].starts_with(&pass), "{out}");
            assert!(lines[6].contains(&format!(" {unit}, backward ")), "{out}");
            assert!(lines[6].ends_with(", burns 0)"), "{out}");
            assert_eq!(
                lines[7..9],
                ["x: 4 -> 7 (0x00000007)", "a[1]: 0 -> 4 (0x00000004)"],
                "{out}"
            );
            let fail = format!("roundtrip FAIL ({engine}, forward ");
            assert!(lines[9].starts_with(&fail), "{out}");
            assert!(
                lines[9].ends_with("the backward run failed: stop SHorizon"),
                "{out}"
            );
            assert!(lines[9].contains("backward stopped, burns "), "{out}");
            assert_eq!(lines[10], "x: 4 -> 0 (0x00000000)", "{out}");
            assert!(lines[11].starts_with(&pass), "{out}");
            assert!(lines[13].starts_with("error: "), "{out}");
            assert!(out.ends_with("x = 4 (0x00000004)\na = [0, 0]\n"), "{out}");
        }
    }
    let none = repl(&[], ":rt");
    assert!(none.starts_with("error: no `fn main` is defined"), "{none}");
    json(
        &repl(
            &["--json", "--engine", "emu"],
            &format!(
                "{session}; :rt; :rt burn x; :engine mir; :rt burn x; :rt x += 1; :undo; :store"
            ),
        ),
        r#"
p=r[5]
assert p['kind']=='roundtrip' and p['ok'] and p['roundtrip_ok'] is True and p['engine']=='emu'
assert p['forward_steps']>0 and p['backward_steps']>0 and p['burns']==0 and p['reason'] is None and p['output']==[]
assert p['store']=={'vars':{'x':4},'arrays':{'a':[0,0]}}
for f,e in ((r[6],'emu'),(r[8],'mir')):
    assert f['kind']=='roundtrip' and f['ok'] and f['roundtrip_ok'] is False and f['engine']==e
    assert f['backward_steps'] is None and f['burns']>=1 and 'SHorizon' in f['reason']
    assert f['store']==p['store']
assert r[8]['burns']==1
assert r[9]['roundtrip_ok'] is True
assert r[10]['kind']=='undo' and r[10]['ok'] and r[10]['store']['vars']['x']==4
assert r[11]['store']=={'vars':{'x':4},'arrays':{'a':[0,0]}}
"#,
    );
    let help = repl(&[], ":help");
    for cmd in [
        ":type EXPR | :t EXPR",
        ":asm",
        ":engine [mir|emu]",
        ":roundtrip [STMT]",
        ":rt",
    ] {
        assert!(help.contains(cmd), "{help}");
    }
}
