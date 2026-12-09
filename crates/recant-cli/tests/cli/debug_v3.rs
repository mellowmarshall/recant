#![doc = "`recant debug` v3 (#1600): `until`/`runtil` conditional runs, conditional watches and enum condition error text, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const SRC: &str = "edition \"2027\"
enum Mode { A, B, C }
enum Tagged { Off, On(u32) }
mv: Mode
t: Tagged
modes: [Mode; 2]
x: u32
flag: bool
big: i64
arr: [u32; 2]
fn main() {
  x += 1;
  x += 1;
  retag mv: Mode::A -> Mode::B;
  x += 1;
  flag ^= 1;
  arr[0] += 5;
  retag modes[0]: Mode::A -> Mode::C;
  retag t: Tagged::Off -> Tagged::On;
  x += 1;
  big -= 3;
  x += 1;
}
";

fn line_of(needle: &str) -> usize {
    1 + SRC.lines().position(|l| l.contains(needle)).unwrap()
}

fn text(commands: &str, flags: &[&str]) -> String {
    let file = Temp::with("debug-v3.rc", SRC);
    let r = recant(
        &[
            vec![
                "debug",
                file.path().to_str().unwrap(),
                "--commands",
                commands,
            ],
            flags.to_vec(),
        ]
        .concat(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    r.out
}

#[test]
fn debug_until_runs_forward_to_each_condition_form() {
    script(
        SRC,
        &[],
        "until x == 2; until mv == Mode::B; until flag == true; until m[2] == 5; until modes[0] != Mode::A; until t.tag == Tagged::On; until big < 0; until x >= 99; until x >= 99",
        r#"
assert all(j['ok'] for j in r[1:])
conds=['x == 2','mv == Mode::B','flag == true','m[2] == 5','modes[0] != Mode::A','t.tag == Tagged::On','big < 0']
assert [j['hit'] for j in r[1:8]]==['until '+c for c in conds]
steps=[j['step'] for j in r[1:8]]
assert steps==sorted(set(steps)) and 0<steps[0] and steps[-1]<r[0]['total_steps']
v=[j['vars'] for j in r]
assert v[1]['x']==2 and v[1]['mv__tag']==0
assert v[2]['mv__tag']==1 and v[2]['flag']==0
assert v[3]['flag']==1 and r[3]['memory'][2]==0
assert r[4]['memory'][2]==5 and r[4]['memory'][0]==0
assert r[5]['memory'][0]==2 and v[5]['t__tag']==0
assert v[6]['t__tag']==1 and v[6]['big__hi']==0
assert v[7]['big__hi']==2**32-1 and v[8]['big__lo']==2**32-3
assert 'hit until big < 0\n' in r[7]['output']
for j in r[8:10]:
 assert j['phase']=='completed' and j['hit'] is None and j['step']==j['total_steps']
"#,
    );
    script(
        SRC,
        &["--named"],
        "until x >= 1; until x >= 1; until mv == modes[1]; until arr[0] == 5",
        r#"
assert all(j['ok'] for j in r[1:])
assert [(j['step'],j['hit']) for j in r[1:3]]==[(1,'until x >= 1'),(2,'until x >= 1')]
assert (r[3]['step'],r[3]['hit'])==(3,'until mv == modes[1]')
assert r[4]['hit']=='until arr[0] == 5' and r[4]['memory'][2]==5
assert r[2]['named']['x']==2 and r[4]['named']['arr']==[5,0]
"#,
    );
}

#[test]
fn debug_runtil_rewinds_to_each_condition_form() {
    script(
        SRC,
        &[],
        "runtil x == 0; continue; runtil modes[0] != Mode::A; runtil t.tag == Tagged::Off; runtil m[2] == 0; runtil flag == false; runtil mv == Mode::A; runtil x > 50; runtil x > 50",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[1]['step']==0 and r[1]['hit'] is None
total=r[0]['total_steps']
assert r[2]['step']==total
conds=['modes[0] != Mode::A','t.tag == Tagged::Off','m[2] == 0','flag == false','mv == Mode::A']
assert [j['hit'] for j in r[3:8]]==['runtil '+c for c in conds]
steps=[j['step'] for j in r[3:8]]
assert steps[0]==total-1 and steps==sorted(set(steps),reverse=True) and steps[-1]>0
v=[j['vars'] for j in r]
assert r[3]['memory'][0]==2 and v[3]['x']==5
assert v[4]['t__tag']==0 and r[4]['memory'][0]==2
assert r[5]['memory'][2]==0 and v[5]['flag']==1
assert v[6]['flag']==0 and v[6]['mv__tag']==1
assert v[7]['mv__tag']==0 and v[7]['x']==2
assert 'hit runtil mv == Mode::A\n' in r[7]['output']
for j in r[8:10]:
 assert j['step']==0 and j['phase']=='entry' and j['hit'] is None
 assert (j['vars'],j['memory'])==(r[0]['vars'],r[0]['memory'])
"#,
    );
}

#[test]
fn debug_until_repeats_on_empty_input_and_prints_human_output() {
    let file = Temp::with("debug-v3-stdin.rc", SRC);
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
        .write_all(b"until x >= 3\n\n\nrunTIL x <= 1\n\n\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    let marks: Vec<_> = shown
        .lines()
        .filter(|l| l.starts_with("step ") || l.starts_with("hit "))
        .map(|l| l.split(" / ").next().unwrap())
        .collect();
    assert_eq!(
        marks,
        [
            "step 0",
            "step 8",
            "hit until x >= 3",
            "step 9",
            "hit until x >= 3",
            "step 10",
            "hit until x >= 3",
            "step 1",
            "hit runtil x <= 1",
            "step 0",
            "hit runtil x <= 1",
            "step 0",
        ],
        "{shown}"
    );
    let shown = text("until mv == Mode::B; print mv; runtil x == 1; help", &[]);
    for needle in [
        "hit until mv == Mode::B\n",
        "mv__tag = 1 (0x00000001)\n",
        "hit runtil x == 1\n",
        "until LHS OP RHS, runtil LHS OP RHS",
        "watch PATH|VAR|STRUCT|m[ADDR] [if LHS OP RHS]",
        "burn, rburn, park, rpark, until, or runtil.",
    ] {
        assert!(shown.contains(needle), "{needle}: {shown}");
    }
    let named = text("until t.tag == Tagged::On", &["--named"]);
    assert!(
        named.contains("hit until t.tag == Tagged::On\n")
            && named.contains("t = { tag: 1, p0: 0 }\n"),
        "{named}"
    );
    let mut kept_child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    kept_child
        .stdin
        .take()
        .unwrap()
        .write_all(b"UNTIL x >= 3\n\nuntil bogus\n\nquit\n")
        .unwrap();
    let kept_out = kept_child.wait_with_output().unwrap();
    let kept = String::from_utf8(kept_out.stdout).unwrap();
    assert!(kept_out.status.success(), "{kept}");
    assert_eq!(
        kept.matches("error: malformed condition `bogus`").count(),
        1,
        "{kept}"
    );
    assert_eq!(kept.matches("hit until x >= 3").count(), 3, "{kept}");
}

#[test]
fn debug_until_stops_first_on_breakpoints_and_watches() {
    let flag = line_of("flag ^= 1");
    let retag = line_of("retag mv");
    script(
        SRC,
        &[],
        &format!(
            "break {flag}; until big < 0; until big < 0; restart; until flag == true; delete 1; restart; watch flag; until big < 0; unwatch flag; until big < 0; watch arr[0]; runtil x == 0; unwatch arr[0]; break {retag} if mv == Mode::A; runtil x == 0; delete 2; runtil x == 0"
        ),
        r#"
assert all(j['ok'] for j in r[1:])
assert r[2]['hit']=='breakpoint 1' and r[2]['vars']['flag']==1 and r[2]['vars']['big__hi']==0
assert r[3]['hit']=='until big < 0' and r[3]['step']>r[2]['step']
assert r[5]['hit']=='breakpoint 1, until flag == true' and r[5]['step']==r[2]['step']
assert r[9]['hit']=='watch flag' and r[9]['step']==r[2]['step']
assert r[11]['hit']=='until big < 0' and r[11]['step']==r[3]['step']
assert r[13]['hit']=='watch arr[0]' and r[13]['memory'][2]==0 and r[13]['vars']['flag']==1
assert r[16]['hit']=='breakpoint 2' and r[16]['vars']['mv__tag']==0 and r[16]['vars']['x']==2
assert 0<r[16]['step']<r[13]['step']
assert r[18]['hit']=='runtil x == 0' and r[18]['step']==0
"#,
    );
}

#[test]
fn debug_conditional_watches_skip_writes_until_the_condition_holds() {
    script(
        SRC,
        &[],
        "watch x if x >= 3; watch mv if mv == Mode::B; watches; c; c; c; c; c; rc; rc; rc; rc; watch x if x == 1; watches; c; c; unwatch x; watches; restart; watch x; watches; c; unwatch mv; unwatch mv; watches",
        r#"
assert all(j['ok'] for i,j in enumerate(r[1:],1) if i!=24), [j for j in r if not j['ok']]
assert r[1]['output']=='watch x if x >= 3\n' and r[2]['output']=='watch mv if mv == Mode::B\n'
assert r[3]['output']=='watches:\n  mv if mv == Mode::B\n  x if x >= 3\n'
assert [j['hit'] for j in r[4:8]]==['watch mv if mv == Mode::B']+['watch x if x >= 3']*3
assert [j['vars']['x'] for j in r[4:8]]==[2,3,4,5] and r[4]['vars']['mv__tag']==1
assert 'hit watch x if x >= 3\n' in r[5]['output']
assert r[8]['phase']=='completed' and r[8]['hit'] is None
assert [j['hit'] for j in r[9:11]]==['watch x if x >= 3']*2
assert [j['vars']['x'] for j in r[9:11]]==[4,3]
assert r[11]['step']==0 and r[11]['hit'] is None and r[12]['step']==0
assert r[13]['output']=='watch x if x == 1\n'
assert r[14]['output']=='watches:\n  mv if mv == Mode::B\n  x if x == 1\n'
assert r[15]['hit']=='watch x if x == 1' and r[15]['step']==1
assert r[16]['hit']=='watch mv if mv == Mode::B' and r[16]['vars']['x']==2
assert r[17]['output']=='removed watch x\n' and r[18]['output']=='watches:\n  mv if mv == Mode::B\n'
assert r[20]['output']=='watch x\n' and r[21]['output']=='watches:\n  mv if mv == Mode::B\n  x\n'
assert r[22]['hit']=='watch x' and r[22]['step']==1
assert r[23]['output']=='removed watch mv\n' and r[24]['error']=='unknown watch mv'
assert r[25]['output']=='watches:\n  x\n'
"#,
    );
    script(
        SRC,
        &[],
        "watch arr if arr[0] == 5; watch m[2] if m[2] == 5; watch modes[0] if modes[0] == Mode::C; watch t if t.tag == Tagged::On; watch flag if x == 99; watches; c; c; c; c; rc; rc; rc; rc",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[6]['output']=='watches:\n  arr if arr[0] == 5\n  flag if x == 99\n  m[2] if m[2] == 5\n  modes[0] if modes[0] == Mode::C\n  t if t.tag == Tagged::On\n'
assert [j['hit'] for j in r[7:10]]==['watch arr if arr[0] == 5, watch m[2] if m[2] == 5','watch modes[0] if modes[0] == Mode::C','watch t if t.tag == Tagged::On']
assert r[7]['memory'][2]==5 and r[8]['memory'][0]==2 and r[9]['vars']['t__tag']==1
assert r[10]['phase']=='completed' and r[10]['hit'] is None
assert r[11]['step']==0 and r[11]['hit'] is None
"#,
    );
}

#[test]
fn debug_malformed_conditions_report_clear_errors_and_keep_state() {
    script(
        SRC,
        &[],
        "step 3; until; runtil; watch x if; watch; until x; runtil x ==; until nope == 1; watch x if nope == 1; watch nope if x == 1; watch x if x; break 1 if m[0] == Mode::B; break 1 if Mode::B == m[0]; until Mode::A == 3; until Mode::A < 3; runtil 0x3 != Mode::A; until true == Mode::B; until Mode::B == false; until mv == 1; until mv < Mode::B; watch mv if mv == Tagged::On; until x == 300000000000; watches; breaks; until m[2] == 5; runtil x == 3",
        r#"
assert r[1]['ok'] and all(j['ok'] for j in r[23:])
e=[j.get('error') for j in r]
for j in r[2:23]:
 assert not j['ok'], j
 assert (j['vars'],j['memory'],j['step'],j['hit'])==(r[1]['vars'],r[1]['memory'],r[1]['step'],r[1]['hit'])
assert e[2]=='expected until LHS OP RHS' and e[3]=='expected runtil LHS OP RHS'
assert e[4]==e[5]=='expected watch TARGET [if LHS OP RHS]'
assert e[6]=='malformed condition `x`: expected LHS OP RHS' and 'malformed condition' in e[7]
assert e[8]==e[9]=='unknown variable `nope`' and e[10]=='unknown watch target `nope`'
assert e[11]=='malformed condition `x`: expected LHS OP RHS'
assert e[12]==e[13]=='`m[0]` is not a unit enum value: `Mode::B` compares only with a unit enum'
assert e[14]==e[15]=='`3` is not a unit enum value: `Mode::A` compares only with a unit enum'
assert e[16]=='`0x3` is not a unit enum value: `Mode::A` compares only with a unit enum'
assert e[17]=='`true` is not a unit enum value: `Mode::B` compares only with a unit enum'
assert e[18]=='`false` is not a unit enum value: `Mode::B` compares only with a unit enum'
assert 'unknown variable' not in ''.join(e[12:19])
assert e[19].startswith('type mismatch: `mv` is enum `Mode`')
assert e[20]=='`<` does not apply to enum `mv`: compare enums with == or !='
assert '`Tagged::On` names enum `Tagged`, not `Mode`' in e[21]
assert 'out of range for u32' in e[22]
assert r[23]['output']=='watches:\n' and r[24]['output']=='breakpoints:\n'
assert r[25]['hit']=='until m[2] == 5' and r[25]['memory'][2]==5
assert r[26]['hit']=='runtil x == 3' and r[26]['vars']['x']==3
"#,
    );
}
