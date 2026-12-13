//! Recursion through procedures with parameters (#2020): both spec
//! examples' run lines on every engine, forward and backward, a backward
//! run to the start store, and the remaining refusals (`R-WF-013` for an
//! array parameter, `R-CHG-010` for shared arguments that would move).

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
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-params");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn run(file: &str, engine: &str, args: &[&str]) -> Ran {
    let mut all = vec!["run", file, "--engine", engine];
    all.extend(args);
    if engine == "mir" {
        all.extend(["--fuel", "70"]);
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
fn recursive_params_run_lines_pass_on_every_engine() {
    for name in ["recursive_params.rc", "recursive_fns.rc"] {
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

#[test]
fn recursive_params_run_backward_to_the_start_on_every_engine() {
    let file = example("recursive_params.rc");
    let set = [
        "--set", "n=4", "--set", "q=3", "--set", "w=2", "--set", "f=5",
    ];
    for engine in ["mir", "emu", "native"] {
        let fwd = run(&file, engine, &set);
        assert_eq!(fwd.code, Exit::Ok, "{engine}: {fwd:?}");
        let end = store(&fwd.out);
        let want = [4, 0, 10, 3, 4, 4, 2, 3, 5, 5, 9, 6];
        assert_eq!(&end[..12], want, "{engine}: {fwd:?}");
        assert!(end[12..].iter().all(|&w| w == 0), "{engine}: {fwd:?}");
        let words: Vec<String> = end.iter().map(u32::to_string).collect();
        let (vars, mem) = words.split_at(28);
        let back_store = format!("{} m {}", vars.join(","), mem.join(","));
        let back = run(&file, engine, &["--store", &back_store, "--backward"]);
        assert_eq!(back.code, Exit::Ok, "{engine}: {back:?}");
        let start = store(&back.out);
        assert_eq!(&start[..12], [4, 0, 0, 3, 0, 0, 2, 0, 0, 5, 0, 0]);
        assert!(start[12..].iter().all(|&w| w == 0), "{engine}: {back:?}");
    }
    let mir = recant(&["mir", &file]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(mir.out.starts_with(
        "vars n acc z q e o w g__a g__b f x y j _tri_k _tri_a _ping_p _ping_ev _ping_od _pong_r _pong_od _pong_ev _walk_k _walk_s__a _walk_s__b _flip_c _flip_u _flip_v _frame_sp\n"
    ));
    assert_eq!(mir.out.matches("\nproc tri__").count(), 1, "{mir:?}");
}

fn check(name: &str, src: &str) -> String {
    let f = Temp::with(name, src);
    let r = recant(&["check", f.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    format!("{}{}", r.out, r.err)
}

#[test]
fn recursive_params_refuse_array_parameters_and_moved_shared_borrows() {
    let arr = check(
        "params-array.rc",
        "y\narray a[4]\n\nprocedure p(array u[4])\n  call p(u)\n\nprocedure main\n  call p(a)\n",
    );
    assert!(arr.contains("R-WF-013"), "{arr}");
    assert!(
        arr.contains("its array parameter `u` has a fixed length; declare it a slice `array u[]`"),
        "{arr}"
    );
    let field = check(
        "params-array-field.rc",
        "struct S { a, array d[2] }\nstruct S g\n\nprocedure p(struct S s)\n  call p(s)\n\nprocedure main\n  call p(g)\n",
    );
    assert!(field.contains("R-WF-013"), "{field}");
    assert!(field.contains("has an array field"), "{field}");
    let shared = check(
        "params-shared.rc",
        "edition \"2027\";\nn: u32;\nk: u32;\nq: u32;\n\nfn f(c: &mut u32, a: &u32, b: &u32, out: &mut u32) {\n  if c != 0 {\n    out += a + b\n    c -= 1\n    cant f(c, a, b, out)\n    c += 1\n  } fi c != 0\n}\n\nfn g(c: &mut u32, a: &u32) {\n  if c != 0 {\n    q += n + a\n    c -= 1\n    cant g(c, a)\n    c += 1\n  } fi c != 0\n}\n\nfn main() {\n  cant f(&mut k, &n, &n, &mut q)\n  cant g(&mut k, &n)\n}\n",
    );
    assert!(
        shared.contains("argument `n` overlaps an earlier shared argument"),
        "{shared}"
    );
    assert!(
        shared.contains("argument `n` aliases a word that the callee reads"),
        "{shared}"
    );
    assert_eq!(shared.matches("R-CHG-010").count(), 2, "{shared}");
}
