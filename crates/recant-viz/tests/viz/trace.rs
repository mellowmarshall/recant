//! Real-program integration tests for `recant-viz --trace FILE.rc`:
//! forward and backward execution capture, 4-state charge transitions
//! (`Zero`, `Live`, `Peak`, `NullZero`), `burn` horizons (`THorizon`),
//! `--store` overrides, `--max-steps` truncation, determinism, HTML5
//! hygiene, and CLI flag validation.

use std::path::{Path, PathBuf};
use std::process::Command;

use recant_viz::arch_scan::find_workspace_root;
use recant_viz::charge_run::Charge;
use recant_viz::trace_page;
use recant_viz::trace_run::{TraceDir, TraceOptions, TraceOutcome, parse_store, trace_file};

const BIN: &str = env!("CARGO_BIN_EXE_recant-viz");

fn example(rel: &str) -> PathBuf {
    find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
        .unwrap()
        .join("spec/lang/examples")
        .join(rel)
}

#[test]
fn call_park_traces_forward_and_backward_with_all_four_charge_states() {
    let tr = trace_file(&example("memory/call_park.rc"), &TraceOptions::default()).unwrap();
    assert_eq!(tr.label, "call_park.rc");
    assert_eq!(tr.start_store, vec![1, 7, 0]);
    assert_eq!(tr.end_store, Some(vec![2, 7, 0]));
    assert_eq!(tr.back_store, Some(vec![1, 7, 0]));
    assert_eq!(tr.forward_outcome, TraceOutcome::Done);
    assert_eq!(tr.backward_outcome, Some(TraceOutcome::Done));
    assert!(!tr.truncated_forward);
    assert!(!tr.truncated_backward);
    assert!(tr.forward_total > 0 && tr.backward_total > 0);
    assert_eq!(tr.frames.len(), tr.forward_total + tr.backward_total);

    // Every one of the four charge states appears in the real trace.
    for want in Charge::ALL {
        assert!(
            tr.frames
                .iter()
                .any(|f| f.regs.iter().any(|(_, _, ch)| *ch == want)),
            "missing charge state {want:?} in call_park.rc trace"
        );
    }

    // Turnaround lands at the last forward frame, immediately before backward starts.
    assert_eq!(tr.frames[tr.turnaround_frame].dir, TraceDir::Forward);
    assert_eq!(tr.frames[tr.turnaround_frame + 1].dir, TraceDir::Backward);

    // Final backward frame restores the entry store (`a=1, b=7, c=0`).
    let last = tr.frames.last().unwrap();
    assert_eq!(last.dir, TraceDir::Backward);
    assert_eq!(last.exec_pc, None);
    let val_of = |var: &str| {
        let r = tr
            .homes
            .iter()
            .position(|h| h.as_deref() == Some(var))
            .unwrap();
        last.regs.iter().find(|(ri, _, _)| *ri == r).unwrap().1
    };
    assert_eq!((val_of("a"), val_of("b"), val_of("c")), (1, 7, 0));
}

#[test]
fn array_reverse_captures_data_memory_forward_and_restores_backward() {
    let tr = trace_file(
        &example("memory/array_reverse.rc"),
        &TraceOptions::default(),
    )
    .unwrap();
    assert_eq!(tr.forward_outcome, TraceOutcome::Done);
    assert_eq!(tr.backward_outcome, Some(TraceOutcome::Done));
    assert_eq!(tr.start_store, vec![0, 3, 0, 2, 10, 20, 30, 40]);
    assert_eq!(tr.end_store, Some(vec![2, 1, 0, 2, 40, 30, 20, 10]));
    assert_eq!(tr.back_store, Some(tr.start_store.clone()));

    let start_mem = vec![(0, 10), (1, 20), (2, 30), (3, 40)];
    let rev_mem = vec![(0, 40), (1, 30), (2, 20), (3, 10)];
    assert_eq!(tr.frames[0].mem, start_mem);
    assert_eq!(tr.frames[tr.turnaround_frame].mem, rev_mem);
    assert_eq!(tr.frames.last().unwrap().mem, start_mem);
}

#[test]
fn burn_program_stops_backward_at_horizon_trap() {
    let tr = trace_file(&example("memory/burn.rc"), &TraceOptions::default()).unwrap();
    assert_eq!(tr.start_store, vec![3, 0]);
    assert_eq!(tr.end_store, Some(vec![0, 3]));
    assert_eq!(tr.forward_outcome, TraceOutcome::Done);
    assert_eq!(
        tr.backward_outcome,
        Some(TraceOutcome::Trap("THorizon".to_string()))
    );
    let last = tr.frames.last().unwrap();
    assert!(
        last.note.contains("THorizon"),
        "expected THorizon note, got {:?}",
        last.note
    );
    // The stopping backward step must point at a BURN instruction.
    let pc = last.exec_pc.expect("horizon frame points at BURN PC");
    assert!(
        tr.disasm[pc as usize].starts_with("BURN"),
        "expected BURN at pc {pc}, got {}",
        tr.disasm[pc as usize]
    );
}

#[test]
fn explicit_store_override_and_max_steps_truncation_work_on_real_programs() {
    let opts = TraceOptions {
        store: Some(parse_store("1, 7, 4").unwrap()),
        max_steps: 200,
    };
    // call_park.rc with c=4 stops forward with TNull on PARKZ c.
    let tr = trace_file(&example("memory/call_park.rc"), &opts).unwrap();
    assert_eq!(tr.forward_outcome, TraceOutcome::Trap("TNull".to_string()));
    assert_eq!(tr.backward_outcome, None);
    assert_eq!(tr.end_store, None);

    // pid_struct.rc runs >20k steps; max_steps=32 caps frames while keeping totals and final frame.
    let pid_opts = TraceOptions {
        store: None,
        max_steps: 32,
    };
    let pid = trace_file(&example("scoped/pid_struct.rc"), &pid_opts).unwrap();
    assert_eq!(pid.forward_outcome, TraceOutcome::Done);
    assert_eq!(pid.backward_outcome, Some(TraceOutcome::Done));
    assert!(pid.truncated_forward);
    assert!(pid.truncated_backward);
    assert!(pid.forward_total > 1000);
    assert_eq!(pid.frames.len(), 64);
    assert!(pid.frames[pid.turnaround_frame].note.contains("Truncated"));
    assert!(pid.frames.last().unwrap().note.contains("Truncated"));
}

#[test]
fn trace_html_is_deterministic_self_contained_and_valid_html5() {
    let path = example("memory/call_park.rc");
    let a = trace_page::html(&trace_file(&path, &TraceOptions::default()).unwrap()).unwrap();
    let b = trace_page::html(&trace_file(&path, &TraceOptions::default()).unwrap()).unwrap();
    assert_eq!(a, b);
    assert!(a.starts_with("<!DOCTYPE html>\n<html lang=\"en\">"));
    for forbidden in ["http://", "https://", "@import", "src=", "href="] {
        assert!(
            !a.contains(forbidden),
            "trace page must not contain {forbidden}"
        );
    }
    // No HTML5 self-closed non-void <span> elements.
    let mut rest = a.as_str();
    while let Some(i) = rest.find("<span") {
        let end = rest[i..].find('>').unwrap();
        let tag = &rest[i..i + end + 1];
        assert!(!tag.ends_with("/>"), "HTML5 self-closed span: {tag}");
        rest = &rest[i + end + 1..];
    }
}

#[test]
fn cli_trace_mode_writes_html_and_refuses_bad_flags() {
    let rc = example("chacha_quarter_round.rc");
    let out_html = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("recant-trace-test.html");
    let _ = std::fs::remove_file(&out_html);
    let st = Command::new(BIN)
        .args([
            "--trace",
            rc.to_str().unwrap(),
            "--store",
            "0x11111111,0x01020304,0x9b8d6f43,0x01234567",
            "--max-steps",
            "500",
            "-o",
            out_html.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let html = std::fs::read_to_string(&out_html).unwrap();
    std::fs::remove_file(&out_html).unwrap();
    assert!(html.contains("chacha_quarter_round.rc — PISA-T time-travel debugger"));
    assert!(html.contains("id=\"trace-data\""));

    for bad in [
        &["--store", "1,2"][..],
        &["--max-steps", "10"],
        &["--trace"],
        &["--trace", rc.to_str().unwrap(), "--arch"],
        &["--trace", rc.to_str().unwrap(), "--cycles", "8"],
        &["--trace", rc.to_str().unwrap(), "--max-steps", "0"],
    ] {
        let out = Command::new(BIN).args(bad).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn q16_import_traces_imported_stdlib_forward_and_backward() {
    let tr = trace_file(&example("scoped/q16_import.rc"), &TraceOptions::default())
        .expect("traces q16_import.rc");
    assert_eq!(tr.forward_outcome, TraceOutcome::Done);
    assert_eq!(tr.backward_outcome, Some(TraceOutcome::Done));
    assert_eq!(tr.back_store.as_deref(), Some(tr.start_store.as_slice()));
    // 1.5 * 2.0 + 0.5 = 3.5 -> ab.val = 0x30000, total.val = 0x38000
    let end = tr.end_store.expect("forward end store");
    assert_eq!(end[3], 0x0003_0000);
    assert_eq!(end[5], 0x0003_8000);
}
