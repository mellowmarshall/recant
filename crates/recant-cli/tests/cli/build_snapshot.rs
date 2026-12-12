use crate::support::{Ran, Temp, no_tools, recant_in};
use recant_cli::exit::Exit;
use recant_emu::machine::{Dir, Res, Trap};
use std::fs;
use std::path::Path;
use std::process::Command;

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

const INLINE_SHORT: &str = "\
edition \"2027\"
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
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
#[budget(data <= 15)]
fn main() {
  acc += x0 * H[15]
  acc += x1 * H[14]
  acc += x2 * H[13]
  acc += x3 * H[12]
  acc += x4 * H[11]
  acc += x5 * H[10]
  acc += x6 * H[9]
  acc += x7 * H[8]
  acc += x8 * H[7]
  acc += x9 * H[6]
  acc += x10 * H[5]
  acc += x11 * H[4]
  acc += x12 * H[3]
  acc += x13 * H[2]
  acc += x14 * H[1]
}
";

const INLINE_FULL: &str = "\
edition \"2027\"
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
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
#[budget(data <= 15)]
fn main() {
  acc += x0 * H[15]
  acc += x1 * H[14]
  acc += x2 * H[13]
  acc += x3 * H[12]
  acc += x4 * H[11]
  acc += x5 * H[10]
  acc += x6 * H[9]
  acc += x7 * H[8]
  acc += x8 * H[7]
  acc += x9 * H[6]
  acc += x10 * H[5]
  acc += x11 * H[4]
  acc += x12 * H[3]
  acc += x13 * H[2]
  acc += x14 * H[1]
  acc += x15 * H[0]
}
";

const FIR_SAMPLES: [i32; 16] = [
    -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0,
    -5100,
];

const SHORT_FIR_ACC: i32 = -57_480_000;

struct Tree(Temp);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let tree = Self(Temp::new(tag));
        fs::create_dir_all(tree.path()).expect("scratch dir");
        for (rel, body) in files {
            let full = tree.path().join(rel);
            fs::create_dir_all(full.parent().expect("parent")).expect("parent dir");
            fs::write(full, body).expect("write file");
        }
        tree
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.path());
    }
}

fn run_build(
    dir: &Path,
    args: &[&str],
    stdin_src: Option<&str>,
    tools: Option<&Path>,
) -> (Ran, u64) {
    let meter = Temp::new("build-snap-meter");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
    cmd.arg("build")
        .args(args)
        .current_dir(dir)
        .env("RECANT_METER_OUT", meter.path());
    if let Some(t) = tools {
        cmd.env("RECANT_TOOLS", t);
    }
    let stdin_file: Option<Temp>;
    if let Some(src) = stdin_src {
        let f = Temp::with("build-snap-stdin", src);
        cmd.stdin(fs::File::open(f.path()).expect("open stdin"));
        stdin_file = Some(f);
    } else {
        stdin_file = None;
    }
    let out = cmd.output().expect("run recant build");
    drop(stdin_file);
    let raw = fs::read_to_string(meter.path()).expect("read meter");
    let work = recant_meter::read_work(&raw).expect("parse meter");
    let code = match out.status.code() {
        Some(0) => Exit::Ok,
        Some(1) => Exit::Diagnostics,
        Some(2) => Exit::Usage,
        Some(3) => Exit::Compile,
        other => panic!("unexpected exit code {other:?}"),
    };
    (
        Ran {
            code,
            out: String::from_utf8(out.stdout).expect("utf8 stdout"),
            err: String::from_utf8(out.stderr).expect("utf8 stderr"),
        },
        work.get(recant_meter::Unit::Parse),
    )
}

fn assert_short_fir_asm_executes_and_reverses(asm: &str, want_words: Option<usize>) {
    let prog = recant_emu::asm::assemble(asm).expect("assemble emitted PISA-T");
    if let Some(words) = want_words {
        assert_eq!(prog.machine.prog.len(), words, "{asm}");
    }
    let mut initial = prog.machine.clone();
    for (i, &sample) in FIR_SAMPLES.iter().enumerate() {
        initial.regs[i + 1] = sample as u32;
    }
    initial.regs[17] = 0;
    let fwd = recant_emu::step::run(10_000, Res::Run(initial.clone()));
    let Res::Stop(Trap::THalt, mut mid) = fwd else {
        panic!("expected THalt forward, got {fwd:?}");
    };
    assert_eq!(mid.regs[17] as i32, SHORT_FIR_ACC);
    for (i, &sample) in FIR_SAMPLES.iter().enumerate() {
        assert_eq!(mid.regs[i + 1] as i32, sample);
    }
    mid.dir = Dir::Backward;
    let bwd = recant_emu::step::run(10_000, Res::Run(mid));
    let Res::Stop(Trap::TPc, back) = bwd else {
        panic!("expected TPc backward, got {bwd:?}");
    };
    assert_eq!(back.regs, initial.regs);
    assert_eq!(back.pc, 0);
    assert_eq!(back.br, 0);
}

#[test]
fn build_parses_root_and_imports_once_across_file_stdin_opt_budgets_and_arrays() {
    let bank_src = BANK.replace("fn main()", "#[budget(data <= 15)]\nfn main()");
    let helper = "\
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
    let arr_app = "\
edition \"2027\"
import \"helper.rc\" as helper
arr: [u32; 4]
total: u32
#[budget(data <= 32)]
fn main() {
  local scratch: [u32; 3] {
    scratch[2] += 1
    cant helper::bump(&mut arr, &mut total)
    scratch[2] -= 1
  } delocal scratch
}
";
    let manifest = "[package]\nname = 'fir'\nversion = '1'\n[energy]\nbudgets = 'limits'\n";
    let tree = Tree::new(
        "build-snap-parse",
        &[
            ("recant.toml", manifest),
            ("limits", "bank.rc main data<=15\n"),
            ("filter.rc", SHORT_FILTER),
            ("bank.rc", BANK),
            ("bank_src.rc", &bank_src),
            ("helper.rc", helper),
            ("arr_app.rc", arr_app),
        ],
    );
    let d = tree.path();
    let no_z3 = no_tools();

    let (r, parsed) = run_build(d, &["bank.rc"], None, None);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(parsed, (BANK.len() + SHORT_FILTER.len()) as u64);
    assert_short_fir_asm_executes_and_reverses(&r.out, Some(67));

    let (r, parsed) = run_build(d, &["bank.rc", "--opt"], None, Some(&no_z3));
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(parsed, (BANK.len() + SHORT_FILTER.len()) as u64);
    assert_short_fir_asm_executes_and_reverses(&r.out, Some(65));

    let (r, parsed) = run_build(d, &["bank_src.rc"], None, None);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(parsed, (bank_src.len() + SHORT_FILTER.len()) as u64);
    assert_short_fir_asm_executes_and_reverses(&r.out, Some(67));

    let (r, parsed) = run_build(d, &["-", "--stdin-filepath", "bank.rc"], Some(BANK), None);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(parsed, (BANK.len() + SHORT_FILTER.len()) as u64);
    assert_short_fir_asm_executes_and_reverses(&r.out, Some(67));

    let (r, parsed) = run_build(
        d,
        &["-", "--stdin-filepath", "bank_src.rc", "--opt"],
        Some(&bank_src),
        Some(&no_z3),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(parsed, (bank_src.len() + SHORT_FILTER.len()) as u64);
    assert_short_fir_asm_executes_and_reverses(&r.out, Some(65));

    let (r, parsed) = run_build(d, &["arr_app.rc", "--json"], None, None);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(parsed, (arr_app.len() + helper.len()) as u64);
    assert!(r.out.contains("\"msize\":9,"), "{}", r.out);

    let (r, parsed) = run_build(d, &["arr_app.rc", "--msize", "8"], None, None);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err
            .contains("--msize 8 is below the declared array memory size 9"),
        "{r:?}"
    );
    assert_eq!(parsed, (arr_app.len() + helper.len()) as u64);

    let (r, parsed) = run_build(d, &["arr_app.rc", "--msize", "16", "--json"], None, None);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(r.out.contains("\"msize\":16,"), "{}", r.out);
    assert_eq!(parsed, (arr_app.len() + helper.len()) as u64);

    let (r, parsed) = run_build(d, &["-", "--json"], Some(INLINE_SHORT), None);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(parsed, INLINE_SHORT.len() as u64);
}

#[test]
fn build_preserves_unoptimized_budgets_and_failure_ordering() {
    let opt_sensitive = "\
edition \"2027\"
a: [u32; 4]
x: u32
y: u32
#[budget(data <= 2)]
fn main() {
  x += 1
  x += 1
  a[1] += x
  y += a[1]
}
";
    let burn_prog = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 1\n  burn x\n}\n";
    let broken_prog = "edition \"2027\"\nx: u32\nfn main() {\n  x += missing\n}\n";
    let tree = Tree::new(
        "build-snap-order",
        &[
            ("opt.rc", opt_sensitive),
            ("burn.rc", burn_prog),
            ("broken.rc", broken_prog),
            ("bad_proj/recant.toml", "not valid toml\n"),
            ("bad_proj/p.rc", "x\nprocedure main\n  x += 1\n"),
        ],
    );
    let d = tree.path();
    let no_z3 = no_tools();

    let out_s = d.join("should_not_exist.s");
    let (r, parsed) = run_build(
        d,
        &[
            "opt.rc",
            "--opt",
            "--msize",
            "2",
            "-o",
            out_s.to_str().expect("utf8"),
        ],
        None,
        Some(&no_z3),
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-NRG-003 over-budget"), "{r:?}");
    assert!(!out_s.exists(), "refused build must not create -o file");
    assert_eq!(parsed, opt_sensitive.len() as u64);

    let r_broken = recant_in(d, &["build", "broken.rc", "--budgets", "missing.budgets"]);
    assert_eq!(r_broken.code, Exit::Diagnostics, "{r_broken:?}");
    assert!(r_broken.err.contains("R-WF-003"), "{r_broken:?}");

    let r_manifest = recant_in(&d.join("bad_proj"), &["build", "p.rc"]);
    assert_eq!(r_manifest.code, Exit::Diagnostics, "{r_manifest:?}");
    assert!(r_manifest.err.contains("R-WF-025"), "{r_manifest:?}");

    let r_burn = recant_in(
        d,
        &[
            "build",
            "burn.rc",
            "--zero-burn",
            "-o",
            out_s.to_str().expect("utf8"),
        ],
    );
    assert_eq!(r_burn.code, Exit::Diagnostics, "{r_burn:?}");
    assert!(r_burn.err.contains("--zero-burn failed"), "{r_burn:?}");
    assert!(!out_s.exists());
}

#[cfg(unix)]
fn atomic_write(dst: &Path, tmp: &Path, body: &str) {
    fs::write(tmp, body).expect("write temp file");
    fs::rename(tmp, dst).expect("atomic rename");
}

#[cfg(unix)]
fn replace_symlink(target: &str, link: &Path, tmp: &Path) {
    let _ = fs::remove_file(tmp);
    std::os::unix::fs::symlink(target, tmp).expect("create temp symlink");
    fs::rename(tmp, link).expect("replace symlink");
}

#[cfg(unix)]
#[test]
fn concurrent_atomic_save_and_symlink_swap_never_emit_over_budget_fir() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let bank_src = BANK.replace("fn main()", "#[budget(data <= 15)]\nfn main()");
    let manifest = "[package]\nname = 'fir'\nversion = '1'\n[energy]\nbudgets = 'limits'\n";
    let tree = Tree::new(
        "build-snap-race",
        &[
            ("imp/recant.toml", manifest),
            ("imp/limits", "bank.rc main data<=15\n"),
            ("imp/filter.rc", FULL_FILTER),
            ("imp/bank.rc", BANK),
            ("imp/bank_src.rc", &bank_src),
            ("root/self_fir.rc", INLINE_FULL),
            ("leaf/config/energy.budgets", ""),
            ("leaf/full-filter.rc", FULL_FILTER),
            ("leaf/short-filter.rc", SHORT_FILTER),
            (
                "leaf/full.rc",
                &BANK.replace("\"filter.rc\"", "\"full-filter.rc\""),
            ),
            (
                "leaf/short.rc",
                &BANK.replace("\"filter.rc\"", "\"short-filter.rc\""),
            ),
            (
                "leaf/limits",
                "full.rc main data<=15\nshort.rc main data<=16\n",
            ),
            ("dir/full/recant.toml", manifest),
            ("dir/full/limits", "bank.rc main data<=15\n"),
            ("dir/full/filter.rc", FULL_FILTER),
            ("dir/full/bank.rc", BANK),
            ("dir/short/recant.toml", manifest),
            ("dir/short/limits", "bank.rc main data<=16\n"),
            ("dir/short/filter.rc", SHORT_FILTER),
            ("dir/short/bank.rc", BANK),
        ],
    );
    let d = tree.path();
    let no_z3 = no_tools();

    struct RaceCase<'a> {
        work: &'a Path,
        args: &'a [&'a str],
        stdin: Option<&'a str>,
        want_words: Option<usize>,
        tools: Option<&'a Path>,
    }

    let run_race = |mutator: Box<dyn Fn(bool) + Send>, cases: &[RaceCase<'_>]| {
        mutator(false);
        let stop = Arc::new(AtomicBool::new(false));
        let swaps = Arc::new(AtomicUsize::new(0));
        let stop_t = Arc::clone(&stop);
        let swaps_t = Arc::clone(&swaps);
        let flipper = std::thread::spawn(recant_meter::carry(move || {
            let mut flip = true;
            while !stop_t.load(Ordering::Relaxed) {
                mutator(flip);
                flip = !flip;
                swaps_t.fetch_add(1, Ordering::Relaxed);
                std::thread::yield_now();
            }
        }));
        while swaps.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        for (c_idx, case) in cases.iter().enumerate() {
            for trial in 0..10 {
                let out_file = case.work.join(format!("out_{c_idx}_{trial}.s"));
                let _ = fs::remove_file(&out_file);
                let out_s = out_file.to_string_lossy().into_owned();
                let mut full_args = case.args.to_vec();
                full_args.push("-o");
                full_args.push(&out_s);
                let (r, _) = run_build(case.work, &full_args, case.stdin, case.tools);
                match r.code {
                    Exit::Ok => {
                        assert!(out_file.exists(), "missing -o file on Ok: {r:?}");
                        let asm = fs::read_to_string(&out_file).expect("read emitted asm");
                        assert_short_fir_asm_executes_and_reverses(&asm, case.want_words);
                    }
                    Exit::Diagnostics => {
                        assert!(r.err.contains("R-NRG-003 over-budget"), "{r:?}");
                        assert!(
                            !out_file.exists(),
                            "over-budget build must not emit -o file"
                        );
                    }
                    other => panic!("unexpected exit {other:?}: {r:?}"),
                }
                let _ = fs::remove_file(&out_file);
            }
        }
        stop.store(true, Ordering::Relaxed);
        flipper.join().expect("flipper thread");
        assert!(swaps.load(Ordering::Relaxed) > 0);
    };

    let imp_dir = d.join("imp");
    let imp_dst = imp_dir.join("filter.rc");
    let imp_tmp = imp_dir.join(".filter.tmp");
    run_race(
        Box::new(move |flip| {
            atomic_write(
                &imp_dst,
                &imp_tmp,
                if flip { SHORT_FILTER } else { FULL_FILTER },
            );
        }),
        &[
            RaceCase {
                work: &imp_dir,
                args: &["bank.rc"],
                stdin: None,
                want_words: Some(67),
                tools: None,
            },
            RaceCase {
                work: &imp_dir,
                args: &["bank.rc", "--opt"],
                stdin: None,
                want_words: Some(65),
                tools: Some(&no_z3),
            },
            RaceCase {
                work: &imp_dir,
                args: &["bank_src.rc"],
                stdin: None,
                want_words: Some(67),
                tools: None,
            },
            RaceCase {
                work: &imp_dir,
                args: &["-", "--stdin-filepath", "bank.rc"],
                stdin: Some(BANK),
                want_words: Some(67),
                tools: None,
            },
            RaceCase {
                work: &imp_dir,
                args: &["-", "--stdin-filepath", "bank_src.rc", "--opt"],
                stdin: Some(&bank_src),
                want_words: Some(65),
                tools: Some(&no_z3),
            },
        ],
    );

    let root_dir = d.join("root");
    let root_dst = root_dir.join("self_fir.rc");
    let root_tmp = root_dir.join(".self_fir.tmp");
    run_race(
        Box::new(move |flip| {
            atomic_write(
                &root_dst,
                &root_tmp,
                if flip { INLINE_SHORT } else { INLINE_FULL },
            );
        }),
        &[RaceCase {
            work: &root_dir,
            args: &["self_fir.rc"],
            stdin: None,
            want_words: None,
            tools: None,
        }],
    );

    let leaf_dir = d.join("leaf");
    let leaf_link = leaf_dir.join("bank.rc");
    let leaf_tmp = leaf_dir.join(".bank.sym");
    run_race(
        Box::new(move |flip| {
            replace_symlink(
                if flip { "short.rc" } else { "full.rc" },
                &leaf_link,
                &leaf_tmp,
            );
        }),
        &[RaceCase {
            work: &leaf_dir,
            args: &["bank.rc", "--budgets", "limits"],
            stdin: None,
            want_words: Some(67),
            tools: None,
        }],
    );

    let parent_dir = d.join("dir");
    let parent_link = parent_dir.join("current");
    let parent_tmp = parent_dir.join(".current.sym");
    run_race(
        Box::new(move |flip| {
            replace_symlink(
                if flip { "short" } else { "full" },
                &parent_link,
                &parent_tmp,
            );
        }),
        &[RaceCase {
            work: &parent_dir,
            args: &["current/bank.rc"],
            stdin: None,
            want_words: Some(67),
            tools: None,
        }],
    );
}
