//! Slices (#2025): both spec examples' run lines on every engine, forward,
//! backward and with `--opt`; backward runs to the start store; the
//! run-time stops in both directions; and the refusals (`R-WF-012` for
//! constant overlaps and written bounds, `R-WF-013`, `R-WF-014`,
//! `R-WF-027`).

use crate::support::{Ran, Temp, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

fn example(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped")
        .join(name);
    p.to_str().expect("utf-8 path").to_owned()
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-slices");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn run(file: &str, engine: &str, args: &[&str]) -> Ran {
    let mut all = vec!["run", file, "--engine", engine];
    all.extend(args);
    if engine == "mir" {
        all.extend(["--fuel", "8"]);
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

fn vars(file: &str) -> usize {
    let mir = recant(&["mir", file]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    mir.out
        .lines()
        .next()
        .expect("a vars line")
        .split(' ')
        .count()
        - 1
}

#[test]
fn slices_run_lines_pass_on_every_engine() {
    for name in ["slice_params.rc", "slice_fns.rc"] {
        let file = example(name);
        for engine in ["mir", "emu", "native"] {
            let r = recant_native(&["test", &file, "--engine", engine], &tmp(), None);
            assert_eq!(r.code, Exit::Ok, "{name} {engine}: {r:?}");
            assert!(r.out.contains("6/6 vectors"), "{name} {engine}: {r:?}");
        }
        let r = recant_native(&["test", &file, "--engine", "both", "--opt"], &tmp(), None);
        assert_eq!(r.code, Exit::Ok, "{name} --opt: {r:?}");
    }
}

/// Run `file` forward from `set` on each engine, check the end of `g`
/// (its first words after the `n` variables) and that the hidden words
/// are zero again, then run backward to the start.
fn round_trip(file: &str, set: &[&str], start: &[u32], end: &[u32]) {
    let n = vars(file);
    for engine in ["mir", "emu", "native"] {
        let fwd = run(file, engine, set);
        assert_eq!(fwd.code, Exit::Ok, "{engine}: {fwd:?}");
        let words = store(&fwd.out);
        assert_eq!(&words[n..n + end.len()], end, "{engine}: {fwd:?}");
        let text: Vec<String> = words.iter().map(u32::to_string).collect();
        let (v, m) = text.split_at(n);
        let back_store = format!("{} m {}", v.join(","), m.join(","));
        let back = run(file, engine, &["--store", &back_store, "--backward"]);
        assert_eq!(back.code, Exit::Ok, "{engine}: {back:?}");
        let first = store(&back.out);
        assert_eq!(&first[n..n + start.len()], start, "{engine}: {back:?}");
        assert!(first[n + start.len()..].iter().all(|&w| w == 0));
    }
}

#[test]
fn slices_run_backward_to_the_start_on_every_engine() {
    let g = ["g[0]=1", "g[1]=2", "g[2]=3", "g[3]=4"];
    let h = ["g[4]=5", "g[5]=6", "g[6]=7", "g[7]=8"];
    let mut set = vec![
        "--set", "lo=1", "--set", "hi=6", "--set", "p=2", "--set", "q=6",
    ];
    for w in g.iter().chain(&h) {
        set.extend(["--set", w]);
    }
    let start = [1, 2, 3, 4, 5, 6, 7, 8];
    let file = example("slice_params.rc");
    round_trip(&file, &set, &start, &[7, 8, 5, 4, 3, 2, 1, 6]);

    let odd = ["g[0]=1", "g[1]=3", "g[2]=5", "g[3]=7"];
    let more = ["g[4]=9", "g[5]=11", "g[6]=13", "g[7]=15"];
    let mut set = vec!["--set", "lo=2", "--set", "hi=6", "--set", "key=10"];
    for w in odd.iter().chain(&more) {
        set.extend(["--set", w]);
    }
    let start = [1, 3, 5, 7, 9, 11, 13, 15];
    let file = example("slice_fns.rc");
    round_trip(&file, &set, &start, &[1, 6, 8, 10, 12, 14, 16, 18]);
    let fwd = run(&file, "emu", &set);
    assert_eq!(&store(&fwd.out)[..6], [10, 0, 3, 2, 6, 32], "{fwd:?}");
}

#[test]
fn slices_stop_out_of_bounds_and_overlapping_in_both_directions() {
    let file = example("slice_params.rc");
    let n = vars(&file);
    let zeros = vec!["0"; n - 4].join(",");
    let cases = [
        ("3,2,0,8", "reversed"),
        ("0,9,0,8", "past"),
        ("0,8,5,3", "overlap"),
    ];
    for (head, why) in cases {
        let at = format!("{head},{zeros} m 1,2,3,4,5,6,7,8");
        for engine in ["mir", "emu", "native"] {
            for dir in [&[][..], &["--backward"][..]] {
                let mut args = vec!["--store", at.as_str()];
                args.extend(dir);
                let r = run(&file, engine, &args);
                assert!(
                    r.out.contains("stop SAssert"),
                    "{why} {engine} {dir:?}: {r:?}"
                );
            }
        }
    }
}

fn check(name: &str, src: &str) -> String {
    let f = Temp::with(name, src);
    let r = recant(&["check", f.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    format!("{}{}", r.out, r.err)
}

#[test]
fn slices_refuse_constant_overlaps_and_written_bounds() {
    let two = "x y\narray g[8]\n\nprocedure two(array a[], array b[])\n  skip\n\n";
    let overlap = check(
        "slice-overlap.rc",
        &format!("{two}procedure main\n  call two(g[0..4], g[3..8])\n"),
    );
    assert!(
        overlap.contains(
            "R-WF-012 aliased-argument: argument `g[3..8]` overlaps earlier argument `g[0..4]`"
        ),
        "{overlap}"
    );
    let whole = check(
        "slice-whole.rc",
        &format!("{two}procedure main\n  call two(g, g[4..8])\n"),
    );
    assert!(
        whole.contains("argument `g[4..8]` aliases earlier argument `g`"),
        "{whole}"
    );
    let disjoint = Temp::with(
        "slice-disjoint.rc",
        &format!(
            "{two}procedure main\n  call two(g[0..4], g[4..8]);\n  call two(g[x..y], g[y..8])\n"
        ),
    );
    let ok = recant(&["check", disjoint.path().to_str().expect("path")]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    let written = check(
        "slice-written.rc",
        "x y\narray g[8]\n\nprocedure two(array a[], n)\n  n += 1\n\nprocedure main\n  call two(g[x..y], x)\n",
    );
    assert!(
        written.contains("a bound of argument `g[x..y]` reads `x`, which `two` writes"),
        "{written}"
    );
    let fixed = check(
        "slice-fixed.rc",
        "x\narray g[8]\n\nprocedure four(array a[4])\n  skip\n\nprocedure s(array b[])\n  call four(b)\n\nprocedure main\n  call s(g)\n",
    );
    assert!(
        fixed.contains("R-WF-014 array-size: argument `b` is a slice of run-time length"),
        "{fixed}"
    );
    let wide = check(
        "slice-wide.rc",
        "x\narray u64 g[2]\n\nprocedure s(array u64 b[])\n  skip\n\nprocedure main\n  call s(g)\n",
    );
    assert!(
        wide.contains("R-WF-027") && wide.contains("a slice holds one-word elements"),
        "{wide}"
    );
    let recursive = check(
        "slice-recursive-fixed.rc",
        "x\narray g[4]\n\nprocedure p(array b[4])\n  call p(b)\n\nprocedure main\n  call p(g)\n",
    );
    assert!(
        recursive.contains("R-WF-013")
            && recursive.contains("its array parameter `b` has a fixed length; declare it a slice"),
        "{recursive}"
    );
}

#[test]
fn slices_with_an_empty_range_never_overlap() {
    let head =
        "a b c d\narray g[8]\n\nprocedure nop(array x[], array y[])\n  skip\n\nprocedure main\n";
    let constant = Temp::with(
        "slice-empty-const.rc",
        &format!("{head}  call nop(g[2..2], g[0..8])\n"),
    );
    let r = recant(&["check", constant.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let runtime = Temp::with(
        "slice-empty-run.rc",
        &format!("{head}  call nop(g[a..b], g[c..d])\n"),
    );
    let file = runtime.path().to_str().expect("path");
    for engine in ["mir", "emu", "native"] {
        let set = |a: &str, b: &str, c: &str, d: &str| {
            let words = [("a", a), ("b", b), ("c", c), ("d", d)];
            words.map(|(k, v)| format!("{k}={v}"))
        };
        let empty = set("2", "2", "0", "8");
        let args: Vec<&str> = empty.iter().flat_map(|kv| ["--set", kv.as_str()]).collect();
        let r = run(file, engine, &args);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        let meet = set("2", "3", "0", "8");
        let args: Vec<&str> = meet.iter().flat_map(|kv| ["--set", kv.as_str()]).collect();
        let r = run(file, engine, &args);
        assert_eq!(r.out.trim(), "stop SAssert", "{engine}: {r:?}");
    }
}
