use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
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

const DENIED_FILTER: &str = "\
edition \"2027\"
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
#[deny(thermodynamic_loss)]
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

const BANK: &str = "\
edition \"2027\"
import \"filter.rc\" as filter
type Sample = i32
const H: [Sample; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
x0: Sample
x1: Sample
x2: Sample
x3: Sample
x4: Sample
x5: Sample
x6: Sample
x7: Sample
x8: Sample
x9: Sample
x10: Sample
x11: Sample
x12: Sample
x13: Sample
x14: Sample
x15: Sample
acc: Sample
#[budget(data <= 16)]
fn main()
  ensures acc == old(acc) + x0 * H[15] + x1 * H[14] + x2 * H[13] + x3 * H[12] + x4 * H[11] + x5 * H[10] + x6 * H[9] + x7 * H[8] + x8 * H[7] + x9 * H[6] + x10 * H[5] + x11 * H[4] + x12 * H[3] + x13 * H[2] + x14 * H[1] + x15 * H[0]
{
  cant filter::accumulate(&x0, &x1, &x2, &x3, &x4, &x5, &x6, &x7, &x8, &x9, &x10, &x11, &x12, &x13, &x14, &x15, &mut acc)
}
// run: { x0 = -11400, x1 = -2700, x2 = -7800, x3 = 900, x4 = -4200, x5 = -9300, x6 = -600, x7 = -5700, x8 = 3000, x9 = -2100, x10 = -7200, x11 = 1500, x12 = -3600, x13 = 5100, x14 = 0, x15 = -5100 } -> { x0 = -11400, x1 = -2700, x2 = -7800, x3 = 900, x4 = -4200, x5 = -9300, x6 = -600, x7 = -5700, x8 = 3000, x9 = -2100, x10 = -7200, x11 = 1500, x12 = -3600, x13 = 5100, x14 = 0, x15 = -5100, acc = -55950000 } with fuel 256 with budget 256
// run: { x0 = 4200, x1 = -900, x2 = 7800, x3 = 2700, x4 = -2400, x5 = 6300, x6 = 1200, x7 = 9900, x8 = 4800, x9 = -900, x10 = 7200, x11 = 1500, x12 = 9600, x13 = 3900, x14 = -1800, x15 = 6300 } -> { x0 = 4200, x1 = -900, x2 = 7800, x3 = 2700, x4 = -2400, x5 = 6300, x6 = 1200, x7 = 9900, x8 = 4800, x9 = -900, x10 = 7200, x11 = 1500, x12 = 9600, x13 = 3900, x14 = -1800, x15 = 6300, acc = 88770000 } with fuel 256 with budget 256
";

const IOBURN: &str = "\
a b

#[deny(thermodynamic_loss)]
procedure main
  in_exch a;
  if a == 0 then
    skip
  else
    b += a;
    burn a
  fi b == 0

// run: {} in [3] -> { b = 3 } with horizon
// run: {} in [0] -> {} with horizon
";

const STREAM: &str = "\
x y
procedure main
  in_exch x;
  x += 2;
  out_commit x;
  in_exch y
// run: {} in [7, 13] -> { x = 9, y = 13 } out [9] with horizon
// run: { } in [7] -> stop SIn out [9]
// run: { x = 5 } in [7] -> stop SNull
";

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

fn metered_check(dir: &Path, args: &[&str], stdin_src: Option<&str>) -> (Ran, u64) {
    let meter = Temp::new("check-snap-meter");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
    cmd.arg("check")
        .args(args)
        .current_dir(dir)
        .env("RECANT_METER_OUT", meter.path());
    let stdin_file: Option<Temp>;
    if let Some(src) = stdin_src {
        let f = Temp::with("check-snap-stdin", src);
        cmd.stdin(fs::File::open(f.path()).expect("open stdin"));
        stdin_file = Some(f);
    } else {
        stdin_file = None;
    }
    let out = cmd.output().expect("run recant");
    drop(stdin_file);
    let raw = fs::read_to_string(meter.path()).expect("read meter");
    let work = recant_meter::read_work(&raw).expect("parse meter");
    let code = match out.status.code() {
        Some(0) => Exit::Ok,
        Some(1) => Exit::Diagnostics,
        Some(2) => Exit::Usage,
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

#[test]
fn gated_named_fir_parses_root_and_import_once() {
    let deny_src = BANK.replace(
        "#[budget(data <= 16)]\n",
        "#[budget(data <= 16)]\n#[deny(thermodynamic_loss)]\n",
    );
    let denied_import = BANK.replace("\"filter.rc\"", "\"denied-filter.rc\"");
    let wrong_src = BANK.replace("old(acc) + x0", "old(acc) + 1 + x0");
    let tree = Tree::new(
        "check-snap-fir",
        &[
            ("config/energy.budgets", ""),
            ("filter.rc", FULL_FILTER),
            ("denied-filter.rc", DENIED_FILTER),
            ("bank.rc", BANK),
            ("deny.rc", &deny_src),
            ("denied-import.rc", &denied_import),
            ("wrong.rc", &wrong_src),
            (
                "limits",
                "bank.rc main data<=16\ndeny.rc main data<=16\ndenied-import.rc main data<=16\n",
            ),
        ],
    );
    let d = tree.path();

    let (r_bank, p_bank) = metered_check(
        d,
        &[
            "bank.rc",
            "--prove",
            "--zero-burn",
            "--budgets",
            "limits",
            "--json",
        ],
        None,
    );
    assert_eq!(r_bank.code, Exit::Ok, "{r_bank:?}");
    assert_eq!(p_bank, (BANK.len() + FULL_FILTER.len()) as u64);

    let (r_deny, p_deny) = metered_check(
        d,
        &[
            "deny.rc",
            "--prove",
            "--zero-burn",
            "--budgets",
            "limits",
            "--json",
        ],
        None,
    );
    assert_eq!(r_deny.code, Exit::Ok, "{r_deny:?}");
    assert_eq!(p_deny, (deny_src.len() + FULL_FILTER.len()) as u64);

    let (r_imp, p_imp) = metered_check(
        d,
        &[
            "denied-import.rc",
            "--prove",
            "--zero-burn",
            "--budgets",
            "limits",
            "--json",
        ],
        None,
    );
    assert_eq!(r_imp.code, Exit::Ok, "{r_imp:?}");
    assert_eq!(p_imp, (denied_import.len() + DENIED_FILTER.len()) as u64);

    let (r_stdin, p_stdin) = metered_check(
        d,
        &[
            "-",
            "--stdin-filepath",
            "bank.rc",
            "--prove",
            "--zero-burn",
            "--budgets",
            "limits",
            "--json",
        ],
        Some(BANK),
    );
    assert_eq!(r_stdin.code, Exit::Ok, "{r_stdin:?}");
    assert_eq!(p_stdin, (BANK.len() + FULL_FILTER.len()) as u64);

    let (r_wrong, p_wrong) =
        metered_check(d, &["wrong.rc", "--prove", "--explain", "--json"], None);
    assert_eq!(r_wrong.code, Exit::Diagnostics, "{r_wrong:?}");
    assert!(
        r_wrong.out.contains("\"outcome\":\"refuted\""),
        "{}",
        r_wrong.out
    );
    assert!(
        r_wrong.out.contains("\"counterexample\":{"),
        "{}",
        r_wrong.out
    );
    assert_eq!(p_wrong, (wrong_src.len() + FULL_FILTER.len()) as u64);
}

#[test]
fn named_io_vectors_preserve_input_words_in_check_deny_and_prove() {
    let tree = Tree::new(
        "check-snap-io",
        &[("ioburn.rc", IOBURN), ("stream.rc", STREAM)],
    );
    let d = tree.path();

    let (burn, p_burn) = metered_check(d, &["ioburn.rc", "--json"], None);
    assert_eq!(burn.code, Exit::Diagnostics, "{burn:?}");
    assert!(burn.out.contains("\"code\":\"R-NRG-004\""), "{}", burn.out);
    assert_eq!(p_burn, IOBURN.len() as u64);

    let (stream, p_stream) = metered_check(d, &["stream.rc", "--prove", "--json"], None);
    assert_eq!(stream.code, Exit::Ok, "{stream:?}");
    assert!(stream.out.contains("\"ok\":true"), "{}", stream.out);
    assert_eq!(p_stream, STREAM.len() as u64);

    let dup_src = BANK.replacen("{ x0 = -11400,", "{ x0 = 7, x0 = -11400,", 1);
    let unknown_src = BANK.replacen("{ x0 = -11400,", "{ x77 = -11400,", 1);
    fs::write(d.join("filter.rc"), FULL_FILTER).expect("filter");
    fs::write(d.join("dup.rc"), &dup_src).expect("dup");
    fs::write(d.join("unknown.rc"), &unknown_src).expect("unknown");

    let dup = recant_in(d, &["check", "dup.rc", "--prove", "--json"]);
    assert_eq!(dup.code, Exit::Usage, "{dup:?}");
    assert!(dup.err.contains("duplicate path `x0`"), "{}", dup.err);

    let unk = recant_in(d, &["check", "unknown.rc", "--prove", "--json"]);
    assert_eq!(unk.code, Exit::Usage, "{unk:?}");
    assert!(unk.err.contains("unknown variable `x77`"), "{}", unk.err);
}

#[cfg(unix)]
#[test]
fn settled_symlink_batch_and_stdin_fir_preserve_display_and_refusal() {
    let base = BANK.replace("#[budget(data <= 16)]\n", "");
    let lib_src = format!(
        "{}\n",
        base.replace("fn main()", "fn run_fir()")
            .split("\n// run:")
            .next()
            .expect("lib body")
    );
    let manifest = "[package]\nname = 'fir'\nversion = '1'\n[energy]\nbudgets = 'limits'\n";
    let tree = Tree::new(
        "check-snap-sym",
        &[
            ("proj/recant.toml", manifest),
            (
                "proj/limits",
                "real/full.rc main data<=15\nreal/lib_user.rc run_fir data<=16\n",
            ),
            ("proj/dir/filter.rc", FULL_FILTER),
            ("proj/real/full.rc", &base),
            ("proj/real/lib_user.rc", &lib_src),
            (
                "proj/z.rc",
                "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n",
            ),
            ("full/recant.toml", manifest),
            ("full/limits", "bank.rc main data<=15\n"),
            ("full/filter.rc", FULL_FILTER),
            ("full/bank.rc", &base),
            (
                "z.rc",
                "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n",
            ),
        ],
    );
    let d = tree.path();
    std::os::unix::fs::symlink("../real/full.rc", d.join("proj/dir/bank.rc"))
        .expect("relative leaf symlink");
    std::os::unix::fs::symlink("../real/lib_user.rc", d.join("proj/dir/lib_link.rc"))
        .expect("relative lib symlink");
    std::os::unix::fs::symlink("full", d.join("current")).expect("dir symlink");

    let (rel, p_rel) = metered_check(&d.join("proj"), &["dir/bank.rc", "--prove", "--json"], None);
    assert_eq!(rel.code, Exit::Diagnostics, "{rel:?}");
    assert!(rel.out.contains("\"file\":\"dir/bank.rc\""), "{}", rel.out);
    assert!(
        rel.out.contains("\"program\":\"real/full.rc\""),
        "{}",
        rel.out
    );
    assert!(rel.out.contains("\"outcome\":\"proved\""), "{}", rel.out);
    assert!(rel.out.contains("\"ok\":false"), "{}", rel.out);
    assert_eq!(p_rel, (base.len() + FULL_FILTER.len()) as u64);

    let lib = recant_in(
        &d.join("proj"),
        &["check", "dir/lib_link.rc", "--library", "--prove", "--json"],
    );
    assert_eq!(lib.code, Exit::Ok, "{lib:?}");
    assert!(
        lib.out.contains("\"file\":\"dir/lib_link.rc\""),
        "{}",
        lib.out
    );
    assert!(
        lib.out.contains("\"program\":\"real/lib_user.rc\""),
        "{}",
        lib.out
    );
    assert!(lib.out.contains("\"outcome\":\"proved\""), "{}", lib.out);

    let batch_leaf = recant_in(&d.join("proj"), &["check", "dir/bank.rc", "z.rc", "--json"]);
    assert_eq!(batch_leaf.code, Exit::Usage, "{batch_leaf:?}");
    assert!(
        batch_leaf.err.contains("symbolic links are excluded"),
        "{}",
        batch_leaf.err
    );

    let dir_sym = recant_in(d, &["check", "current", "--json"]);
    assert_eq!(dir_sym.code, Exit::Usage, "{dir_sym:?}");
    assert!(
        dir_sym.err.contains("symbolic links are excluded"),
        "{}",
        dir_sym.err
    );

    let (single, p_single) = metered_check(d, &["current/bank.rc", "--prove", "--json"], None);
    assert_eq!(single.code, Exit::Diagnostics, "{single:?}");
    assert!(
        single.out.contains("\"file\":\"current/bank.rc\""),
        "{}",
        single.out
    );
    assert!(
        single.out.contains("\"program\":\"bank.rc\""),
        "{}",
        single.out
    );
    assert!(
        single.out.contains("\"outcome\":\"proved\""),
        "{}",
        single.out
    );
    assert_eq!(p_single, (base.len() + FULL_FILTER.len()) as u64);

    let batch = recant_in(
        d,
        &["check", "current/bank.rc", "z.rc", "--prove", "--json"],
    );
    assert_eq!(batch.code, Exit::Diagnostics, "{batch:?}");
    assert!(
        batch
            .out
            .contains("\"file\":\"current/bank.rc\",\"ok\":false"),
        "{}",
        batch.out
    );
    assert!(
        batch.out.contains("\"program\":\"bank.rc\""),
        "{}",
        batch.out
    );
    assert!(
        batch.out.contains("\"outcome\":\"proved\""),
        "{}",
        batch.out
    );
    assert!(
        batch.out.contains("\"file\":\"z.rc\",\"ok\":true"),
        "{}",
        batch.out
    );

    let (stdin_r, p_stdin) = metered_check(
        d,
        &[
            "-",
            "--stdin-filepath",
            "current/bank.rc",
            "--prove",
            "--json",
        ],
        Some(&base),
    );
    assert_eq!(stdin_r.code, Exit::Diagnostics, "{stdin_r:?}");
    assert!(
        stdin_r.out.contains("\"file\":\"current/bank.rc\""),
        "{}",
        stdin_r.out
    );
    assert!(
        stdin_r.out.contains("\"program\":\"bank.rc\""),
        "{}",
        stdin_r.out
    );
    assert!(
        stdin_r.out.contains("\"outcome\":\"proved\""),
        "{}",
        stdin_r.out
    );
    assert_eq!(p_stdin, (base.len() + FULL_FILTER.len()) as u64);

    let missing = recant_in(d, &["check", "current/missing.rc"]);
    assert_eq!(missing.code, Exit::Io, "{missing:?}");
    assert!(
        missing.err.starts_with("recant: current/missing.rc: "),
        "{}",
        missing.err
    );
}
