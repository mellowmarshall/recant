use super::{BuildArgs, compile_prepared, locate, prepare};
use crate::check_snapshot::Input;
use crate::exit::Exit;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const FULL_FILTER: &str = "\
edition \"2027\"
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
fn accumulate(v0: &i32, v1: &i32, v2: &i32, v3: &i32, v4: &i32, v5: &i32, v6: &i32, v7: &i32, v8: &i32, v9: &i32, v10: &i32, v11: &i32, v12: &i32, v13: &i32, v14: &i32, v15: &i32, out: &mut i32) {
  out += v0 * H[15]
  out += v1 * H[14]
  out += v2 * H[13]
  out += v3 * H[12]
  out += v4 * H[11]
  out += v5 * H[10]
  out += v6 * H[9]
  out += v7 * H[8]
  out += v8 * H[7]
  out += v9 * H[6]
  out += v10 * H[5]
  out += v11 * H[4]
  out += v12 * H[3]
  out += v13 * H[2]
  out += v14 * H[1]
  out += v15 * H[0]
}
";

const SHORT_FILTER: &str = "\
edition \"2027\"
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
fn accumulate(v0: &i32, v1: &i32, v2: &i32, v3: &i32, v4: &i32, v5: &i32, v6: &i32, v7: &i32, v8: &i32, v9: &i32, v10: &i32, v11: &i32, v12: &i32, v13: &i32, v14: &i32, v15: &i32, out: &mut i32) {
  out += v0 * H[15]
  out += v1 * H[14]
  out += v2 * H[13]
  out += v3 * H[12]
  out += v4 * H[11]
  out += v5 * H[10]
  out += v6 * H[9]
  out += v7 * H[8]
  out += v8 * H[7]
  out += v9 * H[6]
  out += v10 * H[5]
  out += v11 * H[4]
  out += v12 * H[3]
  out += v13 * H[2]
  out += v14 * H[1]
}
";

const BANK: &str = "\
edition \"2027\"
import \"filter.rc\" as filter
x0: i32
x1: i32
x2: i32
x3: i32
x4: i32
x5: i32
x6: i32
x7: i32
x8: i32
x9: i32
x10: i32
x11: i32
x12: i32
x13: i32
x14: i32
x15: i32
acc: i32
fn main() {
  cant filter::accumulate(&x0, &x1, &x2, &x3, &x4, &x5, &x6, &x7, &x8, &x9, &x10, &x11, &x12, &x13, &x14, &x15, &mut acc)
}
";

const FIR_SAMPLES: [i32; 16] = [
    -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0,
    -5100,
];

const SHORT_FIR_ACC: i32 = -57_480_000;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "recant-build-snap-{}-{n}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }

    fn write(&self, rel: &str, body: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&p, body).expect("write fixture");
        p
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build_args(file: &str, budgets: Option<String>, opt: bool, msize: Option<u32>) -> BuildArgs {
    BuildArgs {
        file: file.to_owned(),
        out: None,
        emit_c: false,
        opt: opt.into(),
        msize,
        budgets,
        stats: false,
        json: false,
        zero_burn: false,
        stdin: false,
        stdin_filepath: None,
    }
}

fn assert_fir_short_runs_and_reverses(compiled: &Compiled, opt: bool) {
    let want_words = if opt { 65 } else { 67 };
    assert_eq!(compiled.program.machine.prog.len(), want_words);
    let mut start: Vec<u32> = FIR_SAMPLES.iter().map(|&v| v as u32).collect();
    start.push(0);
    let fwd = compiled.run(compiled.load(&start, Dir::Forward), 10_000);
    let Outcome::Done(after) = fwd else {
        panic!("expected Done forward, got {fwd:?}");
    };
    assert_eq!(after.len(), 17);
    assert_eq!(after[16] as i32, SHORT_FIR_ACC);
    let bwd = compiled.run(compiled.load(&after, Dir::Backward), 10_000);
    let Outcome::Done(restored) = bwd else {
        panic!("expected Done backward, got {bwd:?}");
    };
    assert_eq!(restored, start);
}

#[test]
fn imported_fir_external_budget_stays_on_initial_snapshot() {
    let dir = Scratch::new("fir-ext");
    dir.write("config/energy.budgets", "");
    let filter = dir.write("filter.rc", FULL_FILTER);
    let bank = dir.write("bank.rc", BANK);
    let limits = dir.write("limits", "bank.rc main data<=15\n");
    let bank_s = bank.to_string_lossy().into_owned();
    let limits_s = limits.to_string_lossy().into_owned();

    for opt in [false, true] {
        fs::write(&filter, FULL_FILTER).expect("write full");
        let input = Input::read_file(&bank_s).expect("read full");
        let prepared = prepare(&input).expect("prepare full");
        fs::write(&filter, SHORT_FILTER).expect("swap to short");
        let err = compile_prepared(
            &build_args(&bank_s, Some(limits_s.clone()), opt, None),
            input,
            prepared,
        )
        .expect_err("full snapshot must still fail budget");
        assert_eq!(err, Exit::Diagnostics);

        let input = Input::read_file(&bank_s).expect("read short");
        let prepared = prepare(&input).expect("prepare short");
        fs::write(&filter, FULL_FILTER).expect("swap to full");
        let (compiled, msize) = compile_prepared(
            &build_args(&bank_s, Some(limits_s.clone()), opt, None),
            input,
            prepared,
        )
        .expect("short snapshot must still pass budget");
        assert_eq!(msize, 0);
        assert_fir_short_runs_and_reverses(&compiled, opt);
    }
}

#[test]
fn imported_fir_source_budget_stays_on_initial_snapshot() {
    let dir = Scratch::new("fir-src");
    let filter = dir.write("filter.rc", FULL_FILTER);
    let budgeted = BANK.replace("fn main()", "#[budget(data <= 15)]\nfn main()");
    let bank = dir.write("bank.rc", &budgeted);
    let bank_s = bank.to_string_lossy().into_owned();

    let input = Input::read_file(&bank_s).expect("read full");
    let prepared = prepare(&input).expect("prepare full");
    fs::write(&filter, SHORT_FILTER).expect("swap to short");
    let err = compile_prepared(&build_args(&bank_s, None, false, None), input, prepared)
        .expect_err("full source-budget snapshot must refuse");
    assert_eq!(err, Exit::Diagnostics);

    let input = Input::read_file(&bank_s).expect("read short");
    let prepared = prepare(&input).expect("prepare short");
    fs::write(&filter, FULL_FILTER).expect("swap to full");
    let (compiled, msize) =
        compile_prepared(&build_args(&bank_s, None, false, None), input, prepared)
            .expect("short source-budget snapshot must pass");
    assert_eq!(msize, 0);
    assert_fir_short_runs_and_reverses(&compiled, false);
}

#[test]
fn declared_and_hidden_local_arrays_stay_pinned_across_disk_edits() {
    let helper_small = "\
edition \"2027\"
fn bump(arr: &mut [u32; 4], out: &mut u32) {
  local tmp: [u32; 2] {
    tmp[1] += 3
    arr[1] += tmp[1]
    out += arr[1]
    tmp[1] -= 3
  } delocal tmp
}
";
    let helper_large = helper_small.replace("[u32; 2]", "[u32; 16]");
    let app_small = "\
edition \"2027\"
import \"helper.rc\" as helper
arr: [u32; 4]
total: u32
fn main() {
  local scratch: [u32; 3] {
    scratch[2] += 1
    cant helper::bump(&mut arr, &mut total)
    scratch[2] -= 1
  } delocal scratch
}
";
    let app_large = app_small.replace("[u32; 3]", "[u32; 20]");
    let dir = Scratch::new("arr-pin");
    let helper = dir.write("helper.rc", helper_small);
    let app = dir.write("app.rc", app_small);
    let app_s = app.to_string_lossy().into_owned();

    let input = Input::read_file(&app_s).expect("read app");
    fs::write(&app, &app_large).expect("overwrite root before prepare");
    let prepared = prepare(&input).expect("prepare pinned root");
    fs::write(&helper, &helper_large).expect("overwrite helper after prepare");
    let (compiled, msize) =
        compile_prepared(&build_args(&app_s, None, false, None), input, prepared)
            .expect("compile with pinned declared arrays");
    assert_eq!(msize, 9);
    let start = vec![0u32; compiled.layout.vars() + msize as usize];
    let Outcome::Done(after) = compiled.run(compiled.load(&start, Dir::Forward), 10_000) else {
        panic!("expected clean run on inferred msize");
    };
    let Outcome::Done(restored) = compiled.run(compiled.load(&after, Dir::Backward), 10_000) else {
        panic!("expected clean reversal");
    };
    assert_eq!(restored, start);

    fs::write(&app, app_small).expect("restore app");
    fs::write(&helper, helper_small).expect("restore helper");
    let input = Input::read_file(&app_s).expect("read app");
    let prepared = prepare(&input).expect("prepare app");
    let err = compile_prepared(&build_args(&app_s, None, false, Some(8)), input, prepared)
        .expect_err("msize 8 below 9");
    assert_eq!(err, Exit::Usage);
}

#[test]
fn opt_evaluates_budgets_on_unoptimized_module() {
    let dir = Scratch::new("opt-unopt-budget");
    let src = "\
edition \"2027\"
x: u32
y: u32
#[budget(data <= 1)]
fn main() {
  x += 1
  x += 1
  y += x
}
";
    let f = dir.write("prog.rc", src);
    let f_s = f.to_string_lossy().into_owned();
    let input = Input::read_file(&f_s).expect("read");
    let prepared = prepare(&input).expect("prepare");
    let err = compile_prepared(&build_args(&f_s, None, true, None), input, prepared)
        .expect_err("unoptimized data=3 must fail data<=1 even with --opt");
    assert_eq!(err, Exit::Diagnostics);

    let pass_src = src.replace("data <= 1", "data <= 3");
    fs::write(&f, &pass_src).expect("write passing");
    let in_raw = Input::read_file(&f_s).expect("read raw");
    let p_raw = prepare(&in_raw).expect("prepare raw");
    let (c_raw, _) =
        compile_prepared(&build_args(&f_s, None, false, None), in_raw, p_raw).expect("raw ok");

    let in_opt = Input::read_file(&f_s).expect("read opt");
    let p_opt = prepare(&in_opt).expect("prepare opt");
    let (c_opt, _) =
        compile_prepared(&build_args(&f_s, None, true, None), in_opt, p_opt).expect("opt ok");
    assert!(c_opt.program.machine.prog.len() < c_raw.program.machine.prog.len());
}

#[test]
fn stdin_location_preserves_unnamed_virtual_and_project_identities() {
    let dir = Scratch::new("stdin-locate");
    dir.write(
        "proj/recant.toml",
        "[package]\nname = 'p'\nversion = '1'\n[energy]\nbudgets = 'p.budgets'\n",
    );
    dir.write("repo/config/energy.budgets", "sub/- main data<=0\n");
    dir.write("real.rc", "x\nprocedure main\n  x += 1\n");

    let unnamed = Input::from_source("-", "x\nprocedure main\n  x += 1\n", true, true);
    assert_eq!(locate(&unnamed, None), ("-".to_owned(), None));

    let virtual_outside = dir.path().join("nope.rc");
    let virtual_outside_s = virtual_outside.to_string_lossy().into_owned();
    let v_in = Input::from_source(
        &virtual_outside_s,
        "x\nprocedure main\n  x += 1\n",
        true,
        false,
    );
    assert_eq!(locate(&v_in, None), (virtual_outside_s, None));

    let proj_virt = dir.path().join("proj/src/virtual.rc");
    let proj_virt_s = proj_virt.to_string_lossy().into_owned();
    let p_in = Input::from_source(&proj_virt_s, "x\nprocedure main\n  x += 1\n", true, false);
    let p_prep = prepare(&p_in).expect("prepare proj virt");
    let (id, root) = locate(&p_in, p_prep.manifest.as_ref());
    assert_eq!(id, "src/virtual.rc");
    assert_eq!(
        root.as_deref(),
        Some(
            fs::canonicalize(dir.path().join("proj"))
                .expect("canon")
                .as_path()
        )
    );
}

#[cfg(unix)]
fn replace_symlink(target: &str, link: &Path) {
    let tmp = link.with_extension("next");
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(target, &tmp).expect("create temp symlink");
    fs::rename(&tmp, link).expect("replace symlink");
}

#[cfg(unix)]
#[test]
fn leaf_and_parent_dir_symlinks_stay_pinned_across_read_prepare_and_compile() {
    let dir = Scratch::new("fir-symlinks");
    dir.write("leaf/config/energy.budgets", "");
    dir.write("leaf/full-filter.rc", FULL_FILTER);
    dir.write("leaf/short-filter.rc", SHORT_FILTER);
    dir.write(
        "leaf/full.rc",
        &BANK.replace("\"filter.rc\"", "\"full-filter.rc\""),
    );
    dir.write(
        "leaf/short.rc",
        &BANK.replace("\"filter.rc\"", "\"short-filter.rc\""),
    );
    let leaf_limits = dir.write(
        "leaf/limits",
        "full.rc main data<=15\nshort.rc main data<=16\n",
    );
    let leaf_link = dir.path().join("leaf/bank.rc");
    let leaf_link_s = leaf_link.to_string_lossy().into_owned();
    let leaf_limits_s = leaf_limits.to_string_lossy().into_owned();

    for swap_before_prepare in [true, false] {
        replace_symlink("full.rc", &leaf_link);
        let input = Input::read_file(&leaf_link_s).expect("read leaf full");
        if swap_before_prepare {
            replace_symlink("short.rc", &leaf_link);
        }
        let prepared = prepare(&input).expect("prepare leaf full");
        if !swap_before_prepare {
            replace_symlink("short.rc", &leaf_link);
        }
        let err = compile_prepared(
            &build_args(&leaf_link_s, Some(leaf_limits_s.clone()), false, None),
            input,
            prepared,
        )
        .expect_err("full leaf symlink must refuse");
        assert_eq!(err, Exit::Diagnostics);

        replace_symlink("short.rc", &leaf_link);
        let input = Input::read_file(&leaf_link_s).expect("read leaf short");
        if swap_before_prepare {
            replace_symlink("full.rc", &leaf_link);
        }
        let prepared = prepare(&input).expect("prepare leaf short");
        if !swap_before_prepare {
            replace_symlink("full.rc", &leaf_link);
        }
        let (compiled, _) = compile_prepared(
            &build_args(&leaf_link_s, Some(leaf_limits_s.clone()), false, None),
            input,
            prepared,
        )
        .expect("short leaf symlink must pass");
        assert_fir_short_runs_and_reverses(&compiled, false);
    }

    let manifest = "[package]\nname = 'fir'\nversion = '1'\n[energy]\nbudgets = 'limits'\n";
    for (name, filter, limit) in [("full", FULL_FILTER, 15), ("short", SHORT_FILTER, 16)] {
        dir.write(&format!("parent/{name}/filter.rc"), filter);
        dir.write(&format!("parent/{name}/bank.rc"), BANK);
        dir.write(&format!("parent/{name}/recant.toml"), manifest);
        dir.write(
            &format!("parent/{name}/limits"),
            &format!("bank.rc main data<={limit}\n"),
        );
    }
    let current = dir.path().join("parent/current");
    let bank_s = current.join("bank.rc").to_string_lossy().into_owned();

    for swap_before_prepare in [true, false] {
        replace_symlink("full", &current);
        let input = Input::read_file(&bank_s).expect("read dir full");
        if swap_before_prepare {
            replace_symlink("short", &current);
        }
        let prepared = prepare(&input).expect("prepare dir full");
        if !swap_before_prepare {
            replace_symlink("short", &current);
        }
        let err = compile_prepared(&build_args(&bank_s, None, false, None), input, prepared)
            .expect_err("full dir symlink must refuse");
        assert_eq!(err, Exit::Diagnostics);

        replace_symlink("short", &current);
        let input = Input::read_file(&bank_s).expect("read dir short");
        if swap_before_prepare {
            replace_symlink("full", &current);
        }
        let prepared = prepare(&input).expect("prepare dir short");
        if !swap_before_prepare {
            replace_symlink("full", &current);
        }
        let (compiled, _) =
            compile_prepared(&build_args(&bank_s, None, false, None), input, prepared)
                .expect("short dir symlink must pass");
        assert_fir_short_runs_and_reverses(&compiled, false);
    }
}
