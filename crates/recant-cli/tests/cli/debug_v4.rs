#![doc = "`recant debug` v4 (#1614): compound conditions (`&&`, `||`, `!`, parentheses), standalone bools and literal-LHS comparisons in `break`, `watch`, `until` and `runtil`, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const SRC: &str = "edition \"2027\"
enum Mode { A, B, C }
struct Cfg { ok: bool, mode: Mode }
mode: Mode
cfg: Cfg
flags: [bool; 2]
x: u32
y: u32
flag: bool
s: i32
b: u8
w64: u64
arr: [u32; 2]
fn main() {
  x += 1;
  x += 1;
  retag mode: Mode::A -> Mode::B;
  flag ^= 1;
  x += 1;
  cfg.ok ^= 1;
  s -= 5;
  b += 255;
  arr[0] += 5;
  x += 1;
  w64 += 4294967296;
  flags[0] ^= 1;
  flag ^= 1;
  y += 1;
  x += 1;
}
";

fn line_of(needle: &str) -> usize {
    1 + SRC.lines().position(|l| l.contains(needle)).unwrap()
}

#[test]
fn debug_until_runs_to_compound_conditions_with_precedence() {
    script(
        SRC,
        &[],
        "until x == 2 && flag; until x >= 3 && mode == Mode::B; restart; until x == 9 || flag; restart; until x == 1 || y == 1 && flag; restart; until (x == 1 || y == 1) && flag; restart; until (x == 5 || y == 1) && !flag; restart; until !(x==1&&!flag); restart; until mode == Mode::B && x >= 2; restart; until !(x < 4) && (cfg.ok || flags[1]) && arr[0]==5; until x==5&&!flag||x==9; until x == 9 && flag",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
total=r[0]['total_steps']
v=[j['vars'] for j in r]
assert r[1]['hit']=='until x == 2 && flag' and (v[1]['x'],v[1]['flag'])==(2,1)
assert r[2]['hit']=='until x >= 3 && mode == Mode::B' and (v[2]['x'],v[2]['mode__tag'])==(3,1)
assert r[4]['hit']=='until x == 9 || flag' and r[4]['step']==r[1]['step']
assert r[6]['hit']=='until x == 1 || y == 1 && flag' and r[6]['step']==1 and v[6]['flag']==0
assert r[8]['hit'] is None and r[8]['step']==total and r[8]['phase']=='completed'
assert r[10]['hit']=='until (x == 5 || y == 1) && !flag'
assert (v[10]['x'],v[10]['y'],v[10]['flag'])==(4,1,0)
assert r[12]['hit']=='until !(x == 1 && !flag)' and r[12]['step']==2 and v[12]['x']==2
assert r[14]['hit']=='until mode == Mode::B && x >= 2'
assert (v[14]['mode__tag'],v[14]['x'],v[14]['flag'])==(1,2,0) and 2<r[14]['step']<r[1]['step']
assert r[16]['hit']=='until !(x < 4) && (cfg.ok || flags[1]) && arr[0] == 5'
assert (v[16]['x'],v[16]['cfg__ok'],r[16]['memory'])==(4,1,[0,0,5,0])
assert r[17]['hit']=='until x == 5 && !flag || x == 9' and r[17]['step']==total-1
assert (v[17]['x'],v[17]['flag'])==(5,0)
assert 'hit until x == 5 && !flag || x == 9\n' in r[17]['output']
assert r[18]['hit'] is None and r[18]['step']==total
"#,
    );
}

#[test]
fn debug_runtil_rewinds_to_compound_conditions() {
    script(
        SRC,
        &[],
        "c; runtil x == 4 && flag; runtil !flag; runtil !flag; runtil !(mode == Mode::B || x > 1); c; runtil Mode::A == mode && 1 <= x; runtil x == 9 || !(x != 0) && false == flag; c; runtil x > 50 || x > 60",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
total=r[0]['total_steps']
v=[j['vars'] for j in r]
assert r[1]['step']==total and v[1]['flag']==0
assert r[2]['hit']=='runtil x == 4 && flag' and (v[2]['x'],v[2]['flag'],r[2]['memory'][0])==(4,1,1)
assert r[3]['hit']==r[4]['hit']=='runtil !flag' and r[4]['step']==r[3]['step']-1
assert (v[3]['x'],v[3]['flag'],v[3]['mode__tag'])==(2,0,1) and r[3]['step']<r[2]['step']
assert r[5]['hit']=='runtil !(mode == Mode::B || x > 1)' and (r[5]['step'],v[5]['x'])==(1,1)
assert r[7]['hit']=='runtil Mode::A == mode && 1 <= x' and (v[7]['mode__tag'],v[7]['x'])==(0,2)
assert 'hit runtil Mode::A == mode && 1 <= x\n' in r[7]['output']
assert r[8]['hit']=='runtil x == 9 || !(x != 0) && false == flag' and r[8]['step']==0
assert r[10]['hit'] is None and r[10]['step']==0 and r[10]['phase']=='entry'
assert (r[10]['vars'],r[10]['memory'])==(r[0]['vars'],r[0]['memory'])
"#,
    );
}

#[test]
fn debug_breaks_and_watches_take_compound_conditions() {
    let flag = line_of("flag ^= 1");
    let y = line_of("y += 1");
    script(
        SRC,
        &[],
        &format!(
            "break {flag} if x == 2 && flag; break main if !flag || x > 1; break {y} if !(flag) && (cfg.ok && flags[0]) && Mode::B == mode && arr[0] >= 5; breaks; c; c; rc; delete 1; delete 2; c; breaks; break {y} if (x == 1; break {y} if x; breaks"
        ),
        &format!(
            r#"
assert all(j['ok'] for j in r[1:12]), [j for j in r if not j['ok']]
total=r[0]['total_steps']
long='!flag && cfg.ok && flags[0] && Mode::B == mode && arr[0] >= 5'
assert r[1]['output']=='breakpoint 1: {flag} if x == 2 && flag\n'
assert r[2]['output']=='breakpoint 2: main if !flag || x > 1\n'
assert r[3]['output']=='breakpoint 3: {y} if '+long+'\n'
assert r[4]['output']=='breakpoints:\n  1: line {flag} if x == 2 && flag\n  2: procedure main if !flag || x > 1\n  3: line {y} if '+long+'\n'
assert r[5]['hit']=='breakpoint 1' and (r[5]['vars']['x'],r[5]['vars']['flag'])==(2,1)
assert 'hit breakpoint 1\n' in r[5]['output']
assert r[6]['hit']=='breakpoint 3' and (r[6]['vars']['y'],r[6]['vars']['flag'])==(1,0)
assert r[6]['memory']==[1,0,5,0] and r[6]['vars']['cfg__ok']==1
assert r[7]['hit']=='breakpoint 3' and r[7]['step']==r[6]['step']-1 and r[7]['vars']['y']==0
assert r[10]['step']==r[6]['step'] and r[10]['hit']=='breakpoint 3'
assert r[11]['output']=='breakpoints:\n  3: line {y} if '+long+'\n'
assert not r[12]['ok'] and r[12]['error']=='malformed condition `(x == 1`: missing `)`'
assert not r[13]['ok'] and r[13]['error']=='malformed condition `x`: expected LHS OP RHS'
assert r[14]['output']==r[11]['output']
"#
        ),
    );
    script(
        SRC,
        &[],
        "watch x if x >= 2 && !flag; watch flags if cfg.ok && flags[0] || x == 99; watch m[2] if !(m[2]==0) && (mode == Mode::B); watch cfg if cfg.ok; watches; c; c; c; c; c; c; rc; rc; watch y if y == 1 &&; watch y if mode; watches",
        r#"
assert all(j['ok'] for j in r[1:14]), [j for j in r if not j['ok']]
shown=['x if x >= 2 && !flag','flags if cfg.ok && flags[0] || x == 99','m[2] if !(m[2] == 0) && mode == Mode::B','cfg if cfg.ok']
assert [j['output'] for j in r[1:5]]==['watch '+t+'\n' for t in shown]
assert r[5]['output']=='watches:\n'+''.join('  '+t+'\n' for t in sorted(shown))
assert [j['hit'] for j in r[6:11]]==['watch '+shown[i] for i in (0,3,2,1,0)]
v=[j['vars'] for j in r]
assert (v[6]['x'],v[6]['flag'])==(2,0) and (v[7]['cfg__ok'],v[7]['x'])==(1,3)
assert r[8]['memory']==[0,0,5,0] and r[9]['memory']==[1,0,5,0]
assert (v[10]['x'],v[10]['flag'])==(5,0) and 'hit watch x if x >= 2 && !flag\n' in r[10]['output']
assert r[11]['hit'] is None and r[11]['phase']=='completed'
assert r[12]['hit']=='watch x if x >= 2 && !flag' and v[12]['x']==4
assert r[13]['hit'] is None and r[13]['step']==0
assert not r[14]['ok'] and r[14]['error']=='malformed condition `y == 1 &&`: expected LHS OP RHS'
assert not r[15]['ok'] and r[15]['error']=='malformed condition `mode`: expected LHS OP RHS'
assert r[16]['output']==r[5]['output']
"#,
    );
}

#[test]
fn debug_standalone_bools_are_conditions_and_other_atoms_are_refused() {
    script(
        SRC,
        &[],
        "until flag; until !flag; restart; until cfg.ok; until flags[0]; runtil !flag; restart; watch x if !cfg.ok && x > 0; c; c; c; c; unwatch x; until !!flag; restart; step; until x; until !x; until mode; until cfg; until bogus; until true; until false; until 1; until -1; until Mode::B; until !true; until flags; until cfg.nope; until m[0]; until flag && x; watch x if !x; watches",
        r#"
assert all(j['ok'] for j in r[1:17]), [j for j in r if not j['ok']]
v=[j['vars'] for j in r]
assert r[1]['hit']=='until flag' and (v[1]['flag'],v[1]['x'])==(1,2)
assert r[2]['hit']=='until !flag' and (v[2]['flag'],v[2]['x'],v[2]['y'])==(0,4,0)
assert r[4]['hit']=='until cfg.ok' and (v[4]['cfg__ok'],v[4]['s'])==(1,0)
assert r[5]['hit']=='until flags[0]' and r[5]['memory']==[1,0,5,0] and v[5]['flag']==1
assert r[6]['hit']=='runtil !flag' and r[6]['step']==r[1]['step']-1 and v[6]['flag']==0
assert r[8]['output']=='watch x if !cfg.ok && x > 0\n'
assert [j['hit'] for j in r[9:12]]==['watch x if !cfg.ok && x > 0']*3
assert [j['vars']['x'] for j in r[9:12]]==[1,2,3]
assert r[12]['hit'] is None and r[12]['phase']=='completed'
assert r[14]['hit'] is None and r[14]['step']==r[0]['total_steps']
e=[j.get('error') for j in r]
atoms=['x','x','mode','cfg','bogus','true','false','1','-1','Mode::B','true','flags','cfg.nope','m[0]','x','x']
assert len(r)==34 and r[33]['output']=='watches:\n'
for j,a in zip(r[17:33],atoms):
 assert not j['ok'] and j['error']=='malformed condition `'+a+'`: expected LHS OP RHS', j
 assert (j['vars'],j['memory'],j['step'],j['hit'])==(r[16]['vars'],r[16]['memory'],1,None)
"#,
    );
}

#[test]
fn debug_literals_compare_on_the_left_but_not_on_both_sides() {
    script(
        SRC,
        &[],
        "until 3 <= x; until 3 < x; restart; until 0 != m[2]; restart; until true == flag; until false == flag; restart; until -5 <= s; restart; until 0 > s; restart; until 0xff == b; restart; until 0x100000000 <= w64; restart; until 2 >= x; until 2 > x; restart; until 1 == 1; until true == false; until 3 < 5; until 300 == b; until -1 == x; until true < flag; until 1 == flag; until true == x; until 0x == x; until 5 < mode; until 3 <= x && 1 == 1; until Mode::B == mode",
        r#"
assert all(j['ok'] for j in r[1:20]) and r[31]['ok'], [j for j in r if not j['ok']]
v=[j['vars'] for j in r]
assert r[1]['hit']=='until 3 <= x' and v[1]['x']==3
assert r[2]['hit']=='until 3 < x' and v[2]['x']==4
assert r[4]['hit']=='until 0 != m[2]' and r[4]['memory'][2]==5 and v[4]['x']==3
assert r[6]['hit']=='until true == flag' and (v[6]['flag'],v[6]['x'])==(1,2)
assert r[7]['hit']=='until false == flag' and (v[7]['flag'],v[7]['x'])==(0,4)
assert r[9]['hit']=='until -5 <= s' and r[9]['step']==1 and v[9]['s']==0
assert r[11]['hit']=='until 0 > s' and v[11]['s']==2**32-5 and v[11]['b']==0
assert r[13]['hit']=='until 0xff == b' and v[13]['b']==255 and r[13]['memory'][2]==0
assert r[15]['hit']=='until 0x100000000 <= w64' and (v[15]['w64__lo'],v[15]['w64__hi'])==(0,1)
assert r[17]['hit']=='until 2 >= x' and r[17]['step']==1
assert r[18]['hit'] is None and r[18]['phase']=='completed' and v[18]['x']==5
e=[j.get('error') for j in r]
for j in r[20:31]:
 assert not j['ok'] and (j['step'],j['hit'])==(0,None), j
assert e[20]=='`1` and `1` are both literals: compare a variable or memory cell'
assert e[21]=='`true` and `false` are both literals: compare a variable or memory cell'
assert e[22]=='`3` and `5` are both literals: compare a variable or memory cell'
assert e[23]=='300 is out of range for u8 (0..=255)'
assert e[24]=='-1 is out of range for u32 (0..=4294967295)'
assert e[25]=='`<` does not apply to bool `flag`'
assert e[26]=='type mismatch: `flag` is bool but `1` is not'
assert e[27]=='type mismatch: `x` is u32 but `true` is not'
assert e[28]=='`0x` is not a decimal or 0x hex integer'
assert e[29]=='`<` does not apply to enum `mode`: compare enums with == or !='
assert e[30]==e[20]
assert r[31]['hit']=='until Mode::B == mode' and v[31]['mode__tag']==1
"#,
    );
}

#[test]
fn debug_malformed_compound_conditions_report_clear_errors_and_keep_state() {
    let deep = format!("until {}x==1{}", "(".repeat(65), ")".repeat(65));
    let nots = format!("until {}flag", "!".repeat(65));
    let fits = format!("until {}x==2{}", "(".repeat(64), ")".repeat(64));
    script(
        SRC,
        &[],
        &format!(
            "until (x == 1; until x == 1 &&; until || x == 1; until (); until x == 1 == 2; until !; until x == 1 ); until x = 1; until x == 1 & flag; until x == 1 | flag; until &&; until x == 1 ||; until x == !flag; until x # 1; until (x == 1)(x == 2); until x == 1 flag; until -; {deep}; {nots}; runtil (x == 1 || flag; {fits}; until x == 3"
        ),
        r#"
e=[j.get('error') for j in r]
for j in r[1:21]:
 assert not j['ok'] and j['error'].startswith('malformed condition `'+j['command'].split(' ',1)[1]+'`: '), j
 assert (j['vars'],j['memory'],j['step'],j['hit'])==(r[0]['vars'],r[0]['memory'],0,None)
d=[x.rsplit('`: ',1)[1] if i not in (8,9,10) else x.split('`: ',1)[1] for i,x in enumerate(e[1:21],1)]
shape='expected LHS OP RHS'
assert d[0]=='missing `)`' and d[1]==d[2]==d[3]==d[5]==d[10]==d[11]==d[12]==shape
assert d[4]=='unexpected `==`' and d[6]=='unexpected `)`'
assert d[7]=='`=` is not an operator: use `==`'
assert d[8]=='`&` is not an operator: use `&&`' and d[9]=='`|` is not an operator: use `||`'
assert d[13]=='unexpected `#`' and d[14]=='unexpected `(`' and d[15]=='unexpected `flag`'
assert d[16]=='unexpected `-`' and d[17]==d[18]=='more than 64 nested `(` or `!`'
assert d[19]=='missing `)`'
assert r[21]['ok'] and r[21]['hit']=='until x == 2' and r[21]['vars']['x']==2
assert r[22]['ok'] and r[22]['hit']=='until x == 3' and r[22]['vars']['x']==3
"#,
    );
}

#[test]
fn debug_compound_conditions_repeat_on_empty_input_and_show_in_help() {
    let file = Temp::with("debug-v4.rc", SRC);
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"until x>=1&&!flag\n\nuntil (x == 1\n\nuntil x && flag\n\nrestart\nruntil flag\nc\nruntil flag || x == 9\n\nquit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    assert_eq!(
        shown.matches("hit until x >= 1 && !flag\n").count(),
        4,
        "{shown}"
    );
    assert_eq!(
        shown
            .matches("error: malformed condition `(x == 1`: missing `)`")
            .count(),
        1,
        "{shown}"
    );
    assert_eq!(
        shown
            .matches("error: malformed condition `x`: expected LHS OP RHS")
            .count(),
        1,
        "{shown}"
    );
    assert_eq!(
        shown.matches("hit runtil flag || x == 9\n").count(),
        2,
        "{shown}"
    );
    assert_eq!(shown.matches("hit runtil flag\n").count(), 0, "{shown}");
    let r = recant(&[
        "debug",
        file.path().to_str().unwrap(),
        "--commands",
        "until !(x==1&&!flag); help",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for needle in [
        "hit until !(x == 1 && !flag)\n",
        "The literal can be on either side (3 < x), but not on both.",
        "A bool path alone\nis a condition (flag).",
        "Combine conditions with !, &&, ||, and ( )",
        "!(x == 1 && !flag) || mode == Mode::B.",
    ] {
        assert!(r.out.contains(needle), "{needle}: {}", r.out);
    }
}
