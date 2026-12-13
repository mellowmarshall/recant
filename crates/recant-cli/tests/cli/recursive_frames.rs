//! Per-call frames for the locals of recursive procedures (#2002): the
//! spec example's run lines on every engine, forward and backward, the
//! frame stack's overflow stop, and the refusal next to raw `m[e]`.

use crate::support::{Ran, Temp, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

fn example() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/recursive_frames.rc");
    p.to_str().expect("utf-8 path").to_owned()
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-frames");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn run(engine: &str, args: &[&str]) -> Ran {
    let file = example();
    let mut all = vec!["run", file.as_str(), "--engine", engine];
    all.extend(args);
    if engine == "mir" {
        all.extend(["--fuel", "70", "--budget", "4"]);
    }
    recant_native(&all, &tmp(), None)
}

fn store(out: &str) -> Vec<u32> {
    let words = out.trim().trim_start_matches('[').trim_end_matches(']');
    words
        .split(", ")
        .map(|w| w.parse().expect("a word"))
        .collect()
}

#[test]
fn recursive_frames_run_lines_pass_on_every_engine() {
    let file = example();
    for engine in ["mir", "emu", "native"] {
        let r = recant_native(&["test", &file, "--engine", engine], &tmp(), None);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("5/5 vectors"), "{engine}: {r:?}");
    }
}

#[test]
fn recursive_frames_run_backward_to_the_start_on_every_engine() {
    let set = ["--set", "n=3", "--set", "d=2", "--set", "q=4"];
    for engine in ["mir", "emu", "native"] {
        let fwd = run(engine, &set);
        assert_eq!(fwd.code, Exit::Ok, "{engine}: {fwd:?}");
        let end = store(&fwd.out);
        assert_eq!(&end[..8], [3, 0, 6, 2, 9, 4, 6, 8], "{engine}: {fwd:?}");
        assert!(end[8..].iter().all(|&w| w == 0), "{engine}: {fwd:?}");
        let words: Vec<String> = end.iter().map(u32::to_string).collect();
        let (vars, mem) = words.split_at(13);
        let back_store = format!("{} m {}", vars.join(","), mem.join(","));
        let back = run(engine, &["--store", &back_store, "--backward"]);
        assert_eq!(back.code, Exit::Ok, "{engine}: {back:?}");
        let start = store(&back.out);
        assert_eq!(&start[..8], [3, 0, 0, 2, 0, 4, 0, 0], "{engine}: {back:?}");
        assert!(start[8..].iter().all(|&w| w == 0), "{engine}: {back:?}");
    }
}

#[test]
fn recursive_frames_overflow_stops_before_the_exchange() {
    for engine in ["mir", "emu", "native"] {
        let full = run(engine, &["--set", "n=64"]);
        assert_eq!(full.code, Exit::Ok, "{engine}: {full:?}");
        assert_eq!(store(&full.out)[2], 2080, "{engine}: {full:?}");
        let over = run(engine, &["--set", "n=65"]);
        assert_eq!(over.out.trim(), "stop SAssert", "{engine}: {over:?}");
    }
    let mir = recant(&["mir", &example()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(
        mir.out
            .starts_with("vars n acc z d c q e o k i a b _frame_sp\n")
    );
    let lines: Vec<&str> = mir.out.lines().collect();
    let at = (lines.iter())
        .position(|l| l.contains("<=> mem"))
        .expect("a frame exchange");
    assert!(lines[at - 1].ends_with("< 64)"), "{}", lines[at - 1]);
}

#[test]
fn recursive_frames_are_refused_next_to_raw_memory_and_absent_when_unneeded() {
    let body = "procedure r\n  if n == 0 then\n    skip\n  else\n    local k = n do\n      n -= 1;\n      call r;\n      n += 1\n    delocal k = n\n  fi n == 0\n\nprocedure main\n";
    let raw = Temp::with(
        "frames-raw.rc",
        &format!("n t\n\n{body}  t <=> m[0];\n  call r;\n  t <=> m[0]\n"),
    );
    let r = recant(&["check", raw.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let all = format!("{}{}", r.out, r.err);
    assert!(all.contains("R-WF-015"), "{r:?}");
    assert!(all.contains("hidden frame stack"), "{r:?}");
    let flat = Temp::with(
        "frames-flat.rc",
        "n k\n\nprocedure r\n  if n == 0 then\n    skip\n  else\n    n -= 1;\n    call r;\n    n += 1\n  fi n == 0\n\nprocedure s\n  local t = n do\n    call leaf\n  delocal t = n\n\nprocedure leaf\n  k += n\n\nprocedure main\n  call r;\n  call s\n",
    );
    let m = recant(&["mir", flat.path().to_str().expect("path")]);
    assert_eq!(m.code, Exit::Ok, "{m:?}");
    assert!(!m.out.contains("_frame"), "{m:?}");
}

const DEEP: &str = "n acc t\n\nprocedure f\n  if n == 0 then\n    skip\n  else\n    local k1 = n + 1 do\n    local k2 = n + 2 do\n    local k3 = n + 3 do\n      n -= 1;\n      call f;\n      n += 1;\n      acc += k1\n    delocal k3 = n + 3\n    delocal k2 = n + 2\n    delocal k1 = n + 1\n  fi n == 0\n\nprocedure main\n  call f;\n  t ^= acc;\n  uncall f\n";

#[test]
fn recursive_frames_overflow_stops_before_a_partial_frame() {
    let deep = Temp::with("frames-deep.rc", DEEP);
    let file = deep.path().to_str().expect("path");
    for engine in ["mir", "emu", "native"] {
        let mut ok = vec!["run", file, "--engine", engine, "--set", "n=21"];
        let mut over = vec!["run", file, "--engine", engine, "--set", "n=22"];
        if engine == "mir" {
            ok.extend(["--fuel", "200", "--budget", "200"]);
            over.extend(["--fuel", "200", "--budget", "200"]);
        }
        let r = recant_native(&ok, &tmp(), None);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert_eq!(store(&r.out)[2], 252, "{engine}: {r:?}");
        let r = recant_native(&over, &tmp(), None);
        assert_eq!(r.out.trim(), "stop SAssert", "{engine}: {r:?}");
        if engine == "native" {
            continue;
        }
        over.push("--json");
        let r = recant_native(&over, &tmp(), None);
        assert!(
            r.out.contains(
                "\"vars\":{\"n\":0,\"acc\":0,\"t\":0,\"k1\":2,\"k2\":3,\"k3\":4,\"_frame_sp\":63}"
            ),
            "{engine}: {r:?}"
        );
    }
}

#[test]
fn recursive_frames_are_refused_next_to_raw_memory_in_a_contract() {
    let src = DEEP.replace(
        "procedure main\n",
        "procedure main\n  requires m[0] == 7\n  ensures m[0] == 7\n",
    );
    let f = Temp::with("frames-contract.rc", &src);
    let r = recant(&["check", f.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let all = format!("{}{}", r.out, r.err);
    assert!(all.contains("R-WF-015"), "{r:?}");
    assert!(all.contains("hidden frame stack"), "{r:?}");
    let plain = Temp::with(
        "frames-contract-flat.rc",
        "n t\n\nprocedure main\n  requires m[0] == 7\n  ensures m[0] == 7\n  t += n\n",
    );
    let r = recant(&["check", plain.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
}
