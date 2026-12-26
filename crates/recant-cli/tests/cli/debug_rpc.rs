#![doc = "End-to-end tests for structured newline-delimited JSON-RPC reversible debugging (`recant debug --rpc`)."]

use crate::script_flag::{Json, parse_json, piped};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const REVERSIBLE_PROG: &str = r#"edition "2027"
x: u32
y: u32
arr: [u32; 2]

fn bump(a: &u32, b: &mut u32) {
  with { let tmp: u32 = a + 1 } {
    b += tmp
  }
}

fn main() {
  cant bump(&x, &mut y)
  arr[0] += y
  x += 2
}
"#;

const AUDIT_BURN_PROG: &str = r#"a b x z
procedure main
  a += 3;
  b += a;
  burn a;
  park x;
  parkz z;
  wakez z;
  wake x;
  b += 1
"#;

fn run_rpc(source: &str, flags: &[&str], requests: &[&str]) -> Vec<Json> {
    let file = Temp::with("debug-rpc.rc", source);
    let mut args = vec!["debug", file.path().to_str().expect("UTF-8"), "--rpc"];
    args.extend_from_slice(flags);
    let mut input = String::new();
    for req in requests {
        input.push_str(req);
        input.push('\n');
    }
    let (code, out, err) = piped(&args, input.as_bytes());
    assert_eq!((code, err.as_str()), (Some(0), ""), "out={out}\nerr={err}");
    assert!(
        !out.contains('\x1b'),
        "ANSI code leaked into RPC stdout: {out:?}"
    );
    assert!(
        !out.contains("debug> "),
        "interactive prompt leaked into RPC stdout: {out:?}"
    );
    let rows: Vec<Json> = out.lines().map(parse_json).collect();
    for row in &rows {
        for key in [
            "schema",
            "ok",
            "id",
            "method",
            "pc",
            "step",
            "total_steps",
            "direction",
            "registers",
            "memory",
            "parks",
            "diff",
            "stopped_reason",
            "error",
        ] {
            assert!(
                row.get(key).is_some(),
                "missing RPC field `{key}` in {row:?}"
            );
        }
        assert_eq!(row.at("schema").as_str(), "recant.debug.rpc.v1");
    }
    rows
}

#[test]
fn rpc_step_and_step_back_restore_exact_registers_memory_and_diffs() {
    let rows = run_rpc(
        REVERSIBLE_PROG,
        &["--set", "x=4", "--set", "arr[0]=10", "--named"],
        &[
            r#"{"id":1,"method":"state"}"#,
            r#"{"id":2,"method":"step"}"#,
            r#"{"id":3,"method":"step","params":{"count":3}}"#,
            r#"{"id":4,"method":"diff"}"#,
            r#"{"id":5,"method":"audit"}"#,
            r#"{"id":6,"method":"step_back","params":{"count":3}}"#,
            r#"{"id":7,"method":"rstep"}"#,
            r#"{"id":8,"method":"continue"}"#,
            r#"{"id":9,"method":"state","params":{"path":"y"}}"#,
            r#"{"id":10,"method":"reverse_continue"}"#,
            r#"{"id":11,"method":"quit"}"#,
            r#"{"id":12,"method":"step"}"#,
        ],
    );
    assert_eq!(rows.len(), 11, "quit must stop reading further requests");
    assert!(rows.iter().all(|r| r.at("ok").as_bool()), "{rows:?}");

    let init_regs = rows[0].at("registers");
    let init_mem = rows[0].at("memory");
    let init_parks = rows[0].at("parks");
    assert_eq!(rows[0].at("id").as_i128(), 1);
    assert_eq!(rows[0].at("step").as_i128(), 0);
    assert_eq!(init_regs.at("x").as_i128(), 4);
    assert_eq!(init_regs.at("y").as_i128(), 0);
    assert_eq!(init_mem.ints(), [10, 0]);
    assert!(rows[0].at("error").is_null());

    assert_eq!(rows[1].at("step").as_i128(), 1);
    assert_eq!(rows[1].at("direction").as_str(), "forward");

    assert_eq!(rows[2].at("step").as_i128(), 4);
    assert_eq!(rows[2].at("diff").at("from").as_i128(), 1);
    assert_eq!(rows[2].at("diff").at("to").as_i128(), 4);
    assert_eq!(rows[3].at("diff"), rows[2].at("diff"));

    let mid_audit = rows[4].at("audit");
    assert!(mid_audit.at("reversible").as_bool());
    assert!(mid_audit.at("zero_burn").as_bool());
    assert_eq!(mid_audit.at("burns").as_i128(), 0);
    assert!(
        !mid_audit.at("ancillas").as_arr().is_empty(),
        "expected ancilla slot in audit: {mid_audit:?}"
    );

    assert_eq!(rows[5].at("step").as_i128(), 1);
    assert_eq!(rows[5].at("direction").as_str(), "backward");
    assert_eq!(rows[6].at("step").as_i128(), 0);
    assert_eq!(rows[6].at("registers"), init_regs);
    assert_eq!(rows[6].at("memory"), init_mem);
    assert_eq!(rows[6].at("parks"), init_parks);

    assert_eq!(rows[7].at("stopped_reason").as_str(), "completed");
    assert_eq!(rows[7].at("registers").at("x").as_i128(), 6);
    assert_eq!(rows[7].at("registers").at("y").as_i128(), 5);
    assert_eq!(rows[7].at("memory").ints(), [15, 0]);
    assert_eq!(rows[7].at("named").at("y").as_i128(), 5);
    assert_eq!(rows[8].at("value").as_str(), "y = 5");

    assert_eq!(rows[9].at("step").as_i128(), 0);
    assert_eq!(rows[9].at("stopped_reason").as_str(), "entry");
    assert_eq!(rows[9].at("registers"), init_regs);
    assert_eq!(rows[9].at("memory"), init_mem);
    assert_eq!(rows[9].at("parks"), init_parks);

    assert_eq!(rows[10].at("stopped_reason").as_str(), "quit");
}

#[test]
fn rpc_breakpoints_watches_and_burn_park_audit_work_forward_and_backward() {
    let rows = run_rpc(
        REVERSIBLE_PROG,
        &["--set", "x=4"],
        &[
            r#"{"id":"bp1","method":"breakpoint_set","params":{"proc":"bump__x_y"}}"#,
            r#"{"id":"bp2","method":"breakpoint_set","params":{"line":15}}"#,
            r#"{"id":"w1","method":"watch","params":{"target":"y"}}"#,
            r#"{"id":"c1","method":"continue"}"#,
            r#"{"id":"c2","method":"continue"}"#,
            r#"{"id":"c3","method":"continue"}"#,
            r#"{"id":"rc1","method":"reverse_continue"}"#,
            r#"{"id":"clr1","method":"breakpoint_clear","params":{"breakpoint_id":1}}"#,
            r#"{"id":"wclr","method":"watch","params":{"action":"clear","target":"y"}}"#,
            r#"{"id":"clrall","method":"breakpoint_clear","params":{"all":true}}"#,
            r#"{"id":"rc2","method":"reverse_continue"}"#,
            r#"{"id":"q","method":"quit"}"#,
        ],
    );
    assert!(rows.iter().all(|r| r.at("ok").as_bool()), "{rows:?}");
    assert_eq!(rows[0].at("id").as_str(), "bp1");
    assert_eq!(rows[0].at("breakpoint").at("id").as_i128(), 1);
    assert_eq!(rows[1].at("breakpoint").at("id").as_i128(), 2);
    assert_eq!(rows[2].at("watches").as_arr().len(), 1);

    assert_eq!(rows[3].at("stopped_reason").as_str(), "breakpoint 1");
    assert_eq!(rows[3].at("pc").at("proc").as_str(), "bump__x_y");

    assert_eq!(rows[4].at("stopped_reason").as_str(), "watch y");
    assert_eq!(rows[4].at("registers").at("y").as_i128(), 5);

    assert_eq!(rows[5].at("stopped_reason").as_str(), "breakpoint 2");
    assert_eq!(rows[5].at("registers").at("x").as_i128(), 6);

    assert_eq!(rows[6].at("direction").as_str(), "backward");
    assert!(
        rows[6].at("stopped_reason").as_str().contains("breakpoint")
            || rows[6].at("stopped_reason").as_str().contains("watch"),
        "{:?}",
        rows[6]
    );

    assert_eq!(rows[7].at("cleared").as_i128(), 1);
    assert_eq!(rows[7].at("breakpoints").as_arr().len(), 1);
    assert_eq!(rows[8].at("watches").as_arr().len(), 0);
    assert_eq!(rows[9].at("cleared").as_i128(), 1);
    assert_eq!(rows[9].at("breakpoints").as_arr().len(), 0);
    assert_eq!(rows[10].at("step").as_i128(), 0);
    assert_eq!(rows[10].at("stopped_reason").as_str(), "entry");

    let burn_rows = run_rpc(
        AUDIT_BURN_PROG,
        &[],
        &[
            r#"{"id":1,"method":"step","params":{"count":5}}"#,
            r#"{"id":2,"method":"audit"}"#,
            r#"{"id":3,"method":"step_back","params":{"count":5}}"#,
            r#"{"id":4,"method":"quit"}"#,
        ],
    );
    assert!(
        burn_rows.iter().all(|r| r.at("ok").as_bool()),
        "{burn_rows:?}"
    );
    let audit = burn_rows[1].at("audit");
    assert!(!audit.at("reversible").as_bool());
    assert!(!audit.at("zero_burn").as_bool());
    assert_eq!(audit.at("burns").as_i128(), 1);
    assert_eq!(audit.at("parks").as_i128(), 4);
    assert_eq!(audit.at("park_flags").at("x").as_str(), "peak");
    assert_eq!(audit.at("park_flags").at("z").as_str(), "NullZero");
    assert_eq!(burn_rows[2].at("step").as_i128(), 0);
    assert_eq!(burn_rows[2].at("parks").at("x").as_str(), "live");
    assert_eq!(burn_rows[2].at("parks").at("z").as_str(), "live");
}

#[test]
fn rpc_recovers_from_malformed_requests_and_rejects_conflicting_flags() {
    let rows = run_rpc(
        REVERSIBLE_PROG,
        &["--set", "x=2"],
        &[
            r#"{"id":1,"method":"step"}"#,
            r#"not json at all"#,
            r#"{"id":2,"method":"no_such_verb"}"#,
            r#"{"id":3,"method":"step","params":{"count":0}}"#,
            r#"{"id":4,"method":"breakpoint_clear","params":{"breakpoint_id":99}}"#,
            r#"{"id":5,"method":"breakpoint_clear","params":{"all":"yes"}}"#,
            r#"{"id":6,"method":"watch","params":{"action":"clear","all":1}}"#,
            r#"{"id":7,"method":"goto","params":{"step":999999}}"#,
            r#"{"id":8,"method":"state"}"#,
            r#"{"id":9,"method":"quit"}"#,
        ],
    );
    assert!(rows[0].at("ok").as_bool());
    let saved_step = rows[0].at("step").as_i128();
    let saved_regs = rows[0].at("registers");
    for (idx, row) in rows[1..=7].iter().enumerate() {
        let n = idx + 1;
        assert!(!row.at("ok").as_bool(), "row {n}: {row:?}");
        assert!(!row.at("error").is_null(), "row {n}: {row:?}");
        assert_eq!(row.at("stopped_reason").as_str(), "error");
        assert_eq!(row.at("step").as_i128(), saved_step);
        assert_eq!(row.at("registers"), saved_regs);
        assert_eq!(row.at("direction").as_str(), "forward", "row {n}: {row:?}");
    }
    assert!(rows[8].at("ok").as_bool());
    assert_eq!(rows[8].at("step").as_i128(), saved_step);
    assert_eq!(rows[8].at("direction").as_str(), "forward");
    assert_eq!(rows[9].at("stopped_reason").as_str(), "quit");

    let file = Temp::with("rpc-flags.rc", REVERSIBLE_PROG);
    let path = file.path().to_str().expect("UTF-8");
    for bad in [
        &["debug", path, "--rpc", "--json"][..],
        &["debug", path, "--rpc", "--commands", "step"],
        &["debug", path, "--rpc", "--rpc"],
    ] {
        let r = recant(bad);
        assert_eq!(r.code, Exit::Usage, "{bad:?}: {r:?}");
    }
}
