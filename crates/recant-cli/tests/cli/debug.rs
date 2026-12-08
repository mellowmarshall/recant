use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

pub(crate) fn check(output: &str, assertions: &str) {
    let code = format!(
        "import json,sys\nr=[json.loads(line) for line in sys.stdin]\nassert r[0]['event']=='start'\n{assertions}\n"
    );
    let mut child = Command::new("python3")
        .args(["-c", &code])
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

pub(crate) fn script(source: &str, flags: &[&str], commands: &str, assertions: &str) {
    let file = Temp::with("debug.rc", source);
    let r = recant(
        &[
            vec![
                "debug",
                file.path().to_str().unwrap(),
                "--json",
                "--commands",
                commands,
            ],
            flags.to_vec(),
        ]
        .concat(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    check(&r.out, assertions);
}

const NESTED: &str = "x\nprocedure leaf\n x += 3\nprocedure outer\n call leaf\nprocedure main\n call outer;\n uncall outer;\n x += 9\n";

#[test]
fn debug_rewinds_words_memory_and_both_park_flags() {
    script(
        "x a z\nprocedure main\n x += 2; x <=> m[a]; park x; parkz z; wakez z; wake x\n",
        &["--store", "3,0,0 m 9,8"],
        "step 4; print; mem; back 4; step 6; goto 0; continue; restart; status",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[0]['vars']=={'x':3,'a':0,'z':0} and r[0]['memory']==[9,8]
assert r[1]['vars']['x']==9 and r[1]['memory']==[5,8] and r[1]['parks']==[1,0,2]
assert '0x00000009' in r[2]['output'] and 'park=NullZero' in r[2]['output']
assert 'm[0] = 5 (0x00000005)' in r[3]['output']
for i in (4,6,8,9):
 assert r[i]['step']==0
 assert (r[i]['vars'],r[i]['memory'],r[i]['parks'])==(r[0]['vars'],r[0]['memory'],r[0]['parks'])
assert r[7]['phase']=='completed' and r[7]['step']==r[7]['total_steps']
"#,
    );
}

#[test]
fn debug_struct_print_watch_and_rewind() {
    script(
        "edition \"2027\"\nstruct Pair { x: u32, y: u32 }\ns: Pair\nfn main() { s.x += 4; s.y += 7; }\n",
        &[],
        "watch s; continue; print s; continue; rcontinue; unwatch s; restart; print s",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[2]['hit']=='watch s' and r[2]['vars']['s__x']==4
assert 's__x = 4' in r[3]['output'] and 's__y = 0' in r[3]['output']
assert r[4]['vars']['s__y']==7 and r[5]['vars']['s__y']==0 and r[5]['hit']=='watch s'
assert all(v==0 for v in r[-1]['vars'].values())
"#,
    );
}

#[test]
fn debug_steps_over_nested_calls_and_uncalls_in_both_directions() {
    script(
        NESTED,
        &[],
        "next; bt; rnext; step 2; bt; finish; rfinish; bt; next; finish; step 2; bt; rfinish; finish; continue; back; rn; bt",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[1]['step']==5 and r[1]['vars']['x']==3
assert r[3]['step']==0 and r[3]['vars']['x']==0
assert [f['proc'] for f in r[5]['backtrace']]==['main','outer','leaf']
assert [f['depth'] for f in r[5]['backtrace']]==[0,1,2]
assert [(f['line'],f['col']) for f in r[5]['backtrace']]==[(7,2),(5,2),(3,2)]
assert r[6]['step']==4 and r[7]['step']==0
assert r[11]['phase']=='completed'
assert r[15]['phase']=='completed' and r[16]['step']==11
assert 'depth=' in r[5]['output']
"#,
    );
    script(
        NESTED,
        &[],
        "goto 7; bt; rfinish; bt; finish; bt; goto 10; rnext; bt",
        r#"
assert all(j['ok'] for j in r[1:])
assert [f['dir'] for f in r[2]['backtrace']]==['forward','backward','backward']
assert r[3]['step']==6 and r[5]['step']==10
assert r[8]['step']==5 and r[8]['vars']['x']==3
"#,
    );
}

#[test]
fn debug_breakpoints_and_watches_in_both_directions() {
    script(
        NESTED,
        &[],
        "break leaf; breaks; continue; continue; rcontinue; rcontinue; delete 1; breaks; break 9; continue; rcontinue; delete 2; watch x; watches; continue; rcontinue; unwatch x; watches",
        r#"
assert all(j['ok'] for j in r[1:])
assert 'breakpoint 1' in r[1]['output'] and '1: procedure leaf' in r[2]['output']
assert [r[i]['step'] for i in (3,4,5,6)]==[2,7,6,3]
assert all(r[i]['hit']=='breakpoint 1' for i in (3,4,5,6))
assert r[8]['output']=='breakpoints:\n'
assert r[10]['step']==11 and r[11]['step']==10
assert r[10]['hit']==r[11]['hit']=='breakpoint 2'
assert r[15]['vars']['x']==9 and r[16]['vars']['x']==0
assert r[15]['hit']==r[16]['hit']=='watch x'
assert r[18]['output']=='watches:\n'
"#,
    );
    script(
        "x a\nprocedure main\n x <=> m[a]; park x; wake x\n",
        &["--store", "3,0 m 9"],
        "watch m[00]; continue; rcontinue; unwatch m[00]; watch x; goto 1; continue; rcontinue",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[2]['memory']==[3] and r[3]['memory']==[9]
assert r[2]['hit']==r[3]['hit']=='watch m[0]'
assert r[7]['parks']==[1,0] and r[8]['parks']==[0,0]
assert r[7]['hit']==r[8]['hit']=='watch x'
"#,
    );
}

#[test]
fn debug_inspects_stops_and_rewinds_without_rerunning() {
    let source = "x\nprocedure inner\n x += 7;\n if x then skip else skip fi 0\nprocedure outer\n call inner\nprocedure main\n call outer\n";
    script(
        source,
        &[],
        "continue; bt; status; back; rcontinue; print",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[1]['phase']=='stopped' and r[1]['stop']=='SAssert' and r[1]['vars']['x']==7
assert [(f['proc'],f['depth']) for f in r[2]['backtrace']]==[('main',0),('outer',1),('inner',2)]
assert r[1]['line']==4 and r[1]['col']==30
assert 'stop SAssert' in r[3]['output'] and 'inner forward depth=2' in r[3]['output']
assert r[4]['stop'] is None and r[5]['phase']=='entry' and r[5]['vars']['x']==0
"#,
    );
    for fuel in ["0", "2"] {
        script(
            source,
            &["--fuel", fuel],
            "continue; bt; rcontinue",
            r#"
assert r[1]['stop']=='SFuel' and r[2]['backtrace']
assert r[3]['step']==0 and r[3]['vars']['x']==0
"#,
        );
    }
    script(
        "x\nprocedure main\n in_exch x; out_commit x\n",
        &["--input", "12"],
        "continue; restart; continue",
        r#"
assert r[1]['vars']['x']==r[3]['vars']['x']==12
assert r[2]['vars']['x']==0
assert r[1]['phase']==r[3]['phase']=='completed'
"#,
    );
}

#[test]
fn debug_backward_optimization_truncation_and_source_listing() {
    let source = "x\nprocedure main\n x += 1;\n x += 2\n";
    script(
        source,
        &["--backward", "--store", "3"],
        "where; step; list 0; p x; continue; restart",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[0]['backtrace'][0]['dir']=='backward'
assert r[2]['vars']['x']==1 and r[5]['vars']['x']==0 and r[6]['vars']['x']==3
assert '->    4  x += 2' in r[1]['output']
assert '->    3  x += 1' in r[3]['output']
"#,
    );
    script(
        source,
        &["--max-events", "1"],
        "continue; status; back; next",
        r#"
assert r[0]['total_steps']==1 and r[0]['executed_steps']==3 and r[0]['truncated']
assert r[1]['phase']=='truncated' and r[1]['vars']['x']==1
assert r[3]['phase']=='entry' and r[3]['vars']['x']==0
assert r[4]['phase']=='truncated'
"#,
    );
    script(
        source,
        &["--opt"],
        "list; break 3; continue; back; goto 0",
        r#"
assert not r[1]['ok'] and not r[2]['ok']
assert r[3]['phase']=='completed' and r[3]['vars']['x']==3 and r[3]['line'] is None
assert r[5]['vars']['x']==0
"#,
    );
    script(
        "x\nprocedure main\n from x == 0 do x += 1 loop skip until x == 5\n",
        &["--budget", "0"],
        "c; rc",
        r#"
assert r[1]['stop']=='SFuel' and r[2]['vars']['x']==0
"#,
    );
}

#[test]
fn debug_bad_commands_leave_state_intact_and_quit_stops_script() {
    script(
        NESTED,
        &[],
        "s; frobnicate; step 0; back -1; next nope; rn 18446744073709551616; goto 999; goto -1; break 0; break absent; watch absent; watch m[0]; delete 9; unwatch x; mem 999; mem 0 18446744073709551615; print absent; finish 2; bt extra; status; ?; q; step",
        r#"
assert r[1]['step']==1
assert len(r)==23
for j in r[2:20]:
 assert not j['ok'],j
 assert (j['vars'],j['memory'],j['parks'],j['step'],j['backtrace'])==(r[1]['vars'],r[1]['memory'],r[1]['parks'],r[1]['step'],r[1]['backtrace'])
assert r[20]['ok'] and r[21]['ok'] and r[22]['command']=='q'
"#,
    );
}

#[test]
fn debug_piped_stdin_repeats_navigation_and_human_output() {
    let file = Temp::with(
        "debug-stdin.rc",
        "x\nprocedure main\n x += 1; x += 2; x += 3\n",
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap(), "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"StEp\n\nprint x\n\nBACK\n\nq\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    check(
        &String::from_utf8_lossy(&out.stdout),
        r#"
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r]==[0,1,2,2,3,2,1,1]
assert r[4]['vars']['x']==6 and r[6]['vars']['x']==1
"#,
    );
    let r = recant(&[
        "debug",
        file.path().to_str().unwrap(),
        "--commands",
        "# comment; ;step\nprint;where;bt;status;help;q",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for text in [
        "step 0",
        "entry",
        "x = 1 (0x00000001)",
        "->",
        "main forward depth=0",
        "last:",
        "Procedure breaks",
        "bye",
    ] {
        assert!(r.out.contains(text), "{text}: {r:?}");
    }
}

#[test]
fn debug_usage_help_completion_and_man() {
    let file = Temp::with("debug-args.rc", "x\nprocedure main\n x += 1\n");
    for flags in [
        vec!["--max-events", "0"],
        vec!["--max-events", "-1"],
        vec!["--max-events", "no"],
        vec!["--max-events"],
        vec!["--bad"],
        vec!["extra.rc"],
        vec!["--json", "--json"],
        vec!["--fuel", "no"],
        vec!["--input", "bad"],
        vec!["--store", "bad"],
    ] {
        let r = recant(&[vec!["debug", file.path().to_str().unwrap()], flags].concat());
        assert_eq!(r.code, Exit::Usage, "{r:?}");
    }
    assert_eq!(recant(&["debug"]).code, Exit::Usage);
    for args in [
        vec!["--help"],
        vec!["completions", "bash"],
        vec!["completions", "zsh"],
        vec!["completions", "fish"],
        vec!["man"],
    ] {
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok);
        assert!(
            r.out.contains("debug") && r.out.replace("\\-", "-").contains("max-events"),
            "{r:?}"
        );
    }
}
