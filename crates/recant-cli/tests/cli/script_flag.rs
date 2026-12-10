#![doc = "`--script FILE` and `--script -` on `recant debug` and `recant repl` (#1695), through the real binary."]

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const PROGRAM: &str = "x\nprocedure main\n x += 2;\n x += 3;\n x += 4\n";
const NAMED: &str = "edition \"2027\"\nx: u32\nfn main() {\n    x += 1;\n    x += 2;\n}\n";
const DEBUG_SCRIPT: &str =
    "# walk two steps\nstep\n\n   \n\tstep\t\n  # then leave\nstatus\nquit\nstep\n";
const REPL_SCRIPT: &str = "// a counter\nx: u32\n\nfn bump() {\n    x += 3;\n}\n:run cant bump()\n:store\n:quit\n:store\n";

fn piped(args: &[&str], input: &[u8]) -> (Option<i32>, String, String) {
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

fn usage(args: &[&str], message: &str) {
    let r = recant(args);
    assert_eq!(r.code, Exit::Usage, "{args:?} {r:?}");
    assert!(
        r.out.is_empty() && r.err.contains(message),
        "{args:?} {r:?}"
    );
}

const DEBUG_JSON: &str = r#"
assert [j['command'] for j in r[1:]]==['step','step','status','quit'], r
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r]==[0,1,2,2,2]
assert r[2]['vars']=={'x':5} and r[4]['output']=='bye\n'
"#;

#[test]
fn script_flag_debug_file_skips_blanks_and_comments_and_stops_at_quit() {
    let file = Temp::with("script-debug.rc", PROGRAM);
    let script = Temp::with("script-debug.txt", DEBUG_SCRIPT);
    let (path, script) = (
        file.path().to_str().unwrap(),
        script.path().to_str().unwrap(),
    );
    let r = recant(&["debug", path, "--json", "--script", script]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    crate::debug::check(&r.out, DEBUG_JSON);
    let text = recant(&["debug", path, "--script", script]);
    assert_eq!((text.code, text.err.as_str()), (Exit::Ok, ""), "{text:?}");
    assert!(
        text.out.ends_with("bye\n") && !text.out.contains("debug> "),
        "{text:?}"
    );
    let same = recant(&["debug", path, "--commands", "step; step; status; quit"]);
    assert_eq!(text.out, same.out);
    let crlf = Temp::with("script-debug-crlf.txt", "step\r\n\r\nquit\r\n");
    let r = recant(&["debug", path, "--script", crlf.path().to_str().unwrap()]);
    let same = recant(&["debug", path, "--commands", "step; quit"]);
    assert_eq!((r.code, r.out), (Exit::Ok, same.out));
}

#[test]
fn script_flag_debug_named_decodes_globals() {
    let file = Temp::with("script-debug-named.rc", NAMED);
    let script = Temp::with("script-debug-named.txt", "step\n\nstep\nquit\n");
    let (path, script) = (
        file.path().to_str().unwrap(),
        script.path().to_str().unwrap(),
    );
    let r = recant(&["debug", path, "--named", "--json", "--script", script]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    crate::debug::check(
        &r.out,
        "assert len(r)==4 and [j['named']['x'] for j in r]==[0,1,3,3], r",
    );
    let text = recant(&["debug", path, "--named", "--script", script]);
    let same = recant(&["debug", path, "--named", "--commands", "step; step; quit"]);
    assert_eq!((text.code, &text.out), (Exit::Ok, &same.out), "{text:?}");
    assert!(text.out.contains("x = 3\n"), "{text:?}");
}

#[test]
fn script_flag_debug_reads_stdin_for_dash() {
    let file = Temp::with("script-debug-stdin.rc", PROGRAM);
    let path = file.path().to_str().unwrap();
    let (code, out, err) = piped(
        &["debug", path, "--json", "--script", "-"],
        DEBUG_SCRIPT.as_bytes(),
    );
    assert_eq!((code, err.as_str()), (Some(Exit::Ok as i32), ""), "{out}");
    crate::debug::check(&out, DEBUG_JSON);
    let (code, out, err) = piped(&["debug", path, "--script", "-"], b"step\n\xff\n");
    assert_eq!(code, Some(Exit::Io as i32), "{err}");
    assert!(out.is_empty() && err.contains("stdin: "), "{out}{err}");
}

#[test]
fn script_flag_debug_rejects_missing_files_and_bad_usage() {
    let file = Temp::with("script-debug-usage.rc", PROGRAM);
    let path = file.path().to_str().unwrap();
    for flags in [&["--json"][..], &[]] {
        let args = [
            &["debug", path, "--script", "missing-debug-script.txt"],
            flags,
        ]
        .concat();
        let r = recant(&args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");
        assert!(r.err.contains("missing-debug-script.txt: "), "{r:?}");
    }
    usage(
        &["debug", path, "--script", "a", "--commands", "step"],
        "--script and --commands cannot be combined",
    );
    usage(
        &["debug", path, "--commands", "", "--script", "-"],
        "--script and --commands cannot be combined",
    );
    usage(&["debug", path, "--script", ""], "--script needs a file");
    usage(
        &["debug", path, "--script", "a", "--script", "b"],
        "--script is given twice",
    );
    usage(&["debug", path, "--script"], "--script needs a value");
}

const REPL_OUT: &str = "defined x\ndefined bump\nx: 0 -> 3 (0x00000003)\nx = 3 (0x00000003)\nbye\n";

#[test]
fn script_flag_repl_file_runs_multiline_definitions_and_stops_at_quit() {
    let script = Temp::with("script-repl.txt", REPL_SCRIPT);
    let script = script.path().to_str().unwrap();
    let r = recant(&["repl", "--script", script]);
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (Exit::Ok, REPL_OUT, "")
    );
    let r = recant(&["repl", "--json", "--script", script]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    crate::repl_v2::json(
        &r.out,
        r#"
assert [j['kind'] for j in r[1:]]==['define','define','run','store','quit'], r
assert all(j['ok'] for j in r[1:]) and r[0]['loaded'] is None
assert r[2]['input'].startswith('fn bump() {') and r[2]['input'].endswith('}')
assert r[3]['store']['vars']=={'x':3}
"#,
    );
}

#[test]
fn script_flag_repl_runs_after_load() {
    let file = Temp::with(
        "script-repl-load.rc",
        "edition \"2027\"\ncount: u32\nfn main() {\n    count += 4;\n}\n",
    );
    let script = Temp::with("script-repl-load.txt", ":run\n\n:store\n:q\n");
    let (path, script) = (
        file.path().to_str().unwrap(),
        script.path().to_str().unwrap(),
    );
    let r = recant(&["repl", "--load", path, "--script", script]);
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (
            Exit::Ok,
            "count: 0 -> 4 (0x00000004)\ncount = 4 (0x00000004)\nbye\n",
            ""
        )
    );
    let r = recant(&["repl", "--load", path, "--json", "--script", script]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    crate::repl_v2::json(
        &r.out,
        &format!(
            "assert r[0]['loaded']=={path:?} and len(r)==4 and r[1]['store']['vars']=={{'count':4}}, r"
        ),
    );
}

#[test]
fn script_flag_repl_reads_stdin_for_dash() {
    let (code, out, err) = piped(&["repl", "--script", "-"], REPL_SCRIPT.as_bytes());
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (Some(Exit::Ok as i32), REPL_OUT, "")
    );
    let (code, out, err) = piped(&["repl", "--json", "--script", "-"], b":store\n\xff\n");
    assert_eq!(code, Some(Exit::Io as i32), "{err}");
    assert!(out.is_empty() && err.contains("stdin: "), "{out}{err}");
}

#[test]
fn script_flag_repl_rejects_missing_files_and_bad_usage() {
    for flags in [&["--json"][..], &[]] {
        let args = [&["repl", "--script", "missing-repl-script.txt"], flags].concat();
        let r = recant(&args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");
        assert!(r.err.contains("missing-repl-script.txt: "), "{r:?}");
    }
    usage(
        &["repl", "--script", "a", "--commands", ":q"],
        "--script and --commands cannot be combined",
    );
    usage(
        &["repl", "--commands", "", "--script", "-"],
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
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    for needle in [
        "[--script FILE | --commands CMDS] [--json] [--named]",
        "recant repl [--load FILE.rc] [--script FILE | --commands \"LINE; ...\"]",
        "--script FILE reads one command",
        "Reads --script FILE (`-` is stdin), --commands",
    ] {
        assert!(help.out.contains(needle), "help has no `{needle}`");
    }
    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(
        man.out.contains(
            ".BI \\-\\-script \" VALUE\"\nRead debugger or REPL commands from FILE, or \\- for stdin\n"
        ),
        "{}",
        man.out
    );
    let shell = |name: &str| recant(&["completions", name]).out;
    let (bash, zsh, fish) = (shell("bash"), shell("zsh"), shell("fish"));
    for cmd in ["debug", "repl"] {
        let block = bash
            .split(&format!("\n    {cmd})\n"))
            .nth(1)
            .and_then(|rest| rest.split("\n    esac\n").next())
            .unwrap_or_else(|| panic!("bash has no `{cmd}` block"));
        let value = block
            .split("--script)")
            .nth(1)
            .unwrap_or_else(|| panic!("bash `{cmd}` has no --script value"));
        let value = value.split(";;").next().unwrap();
        assert!(value.contains("compgen -f --"), "bash {cmd}: {value}");
        assert!(block.contains("--script"), "bash {cmd} flag list");
        let line = zsh
            .split(&format!("\n        {cmd})\n"))
            .nth(1)
            .and_then(|rest| rest.lines().find(|l| l.contains("'--script[")))
            .unwrap_or_else(|| panic!("zsh `{cmd}` has no --script"));
        assert!(
            line.trim_end_matches(" \\").ends_with(":value:_files'"),
            "zsh {cmd}: {line}"
        );
        let line = fish
            .lines()
            .find(|l| {
                l.contains(&format!("__fish_seen_subcommand_from {cmd}'"))
                    && l.contains(" -l script ")
            })
            .unwrap_or_else(|| panic!("fish `{cmd}` has no --script"));
        assert!(
            line.contains(" -r ") && !line.contains(" -x "),
            "fish {cmd}: {line}"
        );
    }
}
