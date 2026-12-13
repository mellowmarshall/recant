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

fn json_string_after<'a>(json: &'a str, needle: &str) -> &'a str {
    let start = json.find(needle).expect(needle) + needle.len();
    let bytes = json.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return &json[start..i],
            _ => i += 1,
        }
    }
    panic!("unterminated JSON string after {needle}");
}

#[test]
fn deny_thermodynamic_loss_on_declared_arrays_with_and_without_run_lines() {
    let single =
        "edition \"2027\"\na: [u32; 4]\n#[deny(thermodynamic_loss)]\nfn main() { a[2] += 9 }\n";
    let helper = "edition \"2027\"\nfn bump(arr: &mut [u32; 4], out: &mut u32) {\n  local tmp: [u32; 2] {\n    tmp[1] += 3\n    arr[3] += tmp[1]\n    out += arr[3]\n    tmp[1] -= 3\n  } delocal tmp\n}\n";
    let multi_imp = "edition \"2027\"\nimport \"helper.rc\" as helper\nstruct Pair { x: u32, y: u32 }\na: [u32; 4]\nb: [Pair; 2]\ntotal: u32\n#[deny(thermodynamic_loss)]\nfn main() {\n  b[1].y += 4\n  cant helper::bump(&mut a, &mut total)\n}\n";
    let imp_denied = "edition \"2027\"\n#[deny(thermodynamic_loss)]\nfn touch(arr: &mut [u32; 4]) {\n  arr[2] += 9\n}\n";
    let imp_root = "edition \"2027\"\nimport \"imp_denied.rc\" as imp\na: [u32; 4]\nfn main() {\n  cant imp::touch(&mut a)\n}\n";
    let tier_a = "edition \"2027\"\na: [u32; 4]\nx0: u32\nx1: u32\nx2: u32\nx3: u32\n#[deny(thermodynamic_loss)]\nfn main() {\n  x0 += 1; x1 += 2; x2 += 3; x3 += 4\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  x0 += x1; x1 ^= x2; x2 += x3; x3 ^= x0\n  a[2] += x0\n}\n";
    let named_run = format!("{single}// run: {{ a[2] = 1 }} -> {{ a[2] = 10 }}\n");
    let flat_run = format!("{single}// run: [0] m [0, 0, 1, 0] -> [0] m [0, 0, 10, 0]\n");
    let tree = Tree::new(
        "check-snap-arr-deny",
        &[
            ("single.rc", single),
            ("helper.rc", helper),
            ("multi_imp.rc", multi_imp),
            ("imp_denied.rc", imp_denied),
            ("imp_root.rc", imp_root),
            ("tier_a.rc", tier_a),
            ("named_run.rc", &named_run),
            ("flat_run.rc", &flat_run),
        ],
    );
    let d = tree.path();

    let human = recant_in(d, &["check", "single.rc"]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(human.out.is_empty(), "{human:?}");
    assert!(human.err.contains("R-NRG-004"), "{human:?}");
    assert!(human.err.contains("on the all-zero store:"), "{human:?}");
    assert!(
        !human.err.contains("SMem") && !human.err.contains("TMem"),
        "{human:?}"
    );

    for (file, want_parse) in [
        ("single.rc", single.len()),
        ("multi_imp.rc", multi_imp.len() + helper.len()),
        ("imp_root.rc", imp_root.len() + imp_denied.len()),
    ] {
        let (cj, parsed) = metered_check(d, &[file, "--json"], None);
        assert_eq!(cj.code, Exit::Diagnostics, "{file}: {cj:?}");
        assert!(cj.err.is_empty(), "{file}: {cj:?}");
        assert!(
            cj.out.contains("\"code\":\"R-NRG-004\""),
            "{file}: {}",
            cj.out
        );
        assert_eq!(parsed, want_parse as u64, "{file}");

        let aj = recant_in(d, &["analyze", file, "--json"]);
        assert_eq!(aj.code, Exit::Diagnostics, "{file}: {aj:?}");
        assert!(aj.err.is_empty(), "{file}: {aj:?}");
        let refusals = aj
            .out
            .split("\"refusals\":[{")
            .nth(1)
            .expect("analyze refusal");
        let analyze_msg = json_string_after(refusals, "\"message\":\"");
        let check_msg = json_string_after(&cj.out, "\"message\":\"");
        assert_eq!(
            check_msg,
            format!("on the all-zero store: {analyze_msg}"),
            "{file}"
        );
    }

    let tier_a_an = recant_in(d, &["analyze", "tier_a.rc", "--json"]);
    assert_eq!(tier_a_an.code, Exit::Ok, "{tier_a_an:?}");
    assert!(tier_a_an.err.is_empty(), "{tier_a_an:?}");
    assert!(
        tier_a_an.out.contains("\"tier\":\"A\""),
        "{}",
        tier_a_an.out
    );
    assert!(
        tier_a_an.out.contains("\"stopped\":null"),
        "{}",
        tier_a_an.out
    );
    let (tier_a_ck, p_tier_a) = metered_check(d, &["tier_a.rc", "--json"], None);
    assert_eq!(tier_a_ck.code, Exit::Ok, "{tier_a_ck:?}");
    assert_eq!(tier_a_ck.out, "[]\n");
    assert!(tier_a_ck.err.is_empty(), "{tier_a_ck:?}");
    assert_eq!(p_tier_a, tier_a.len() as u64);

    for (file, want_parse) in [
        ("named_run.rc", named_run.len()),
        ("flat_run.rc", flat_run.len()),
    ] {
        let (cj, parsed) = metered_check(d, &[file, "--json"], None);
        assert_eq!(cj.code, Exit::Diagnostics, "{file}: {cj:?}");
        assert!(cj.err.is_empty(), "{file}: {cj:?}");
        assert!(
            cj.out.contains("\"code\":\"R-NRG-004\""),
            "{file}: {}",
            cj.out
        );
        assert!(
            cj.out
                .contains("\"message\":\"on the run from [0x0, 0x0, 0x0, 0x1, 0x0]: "),
            "{file}: {}",
            cj.out
        );
        assert!(!cj.out.contains("all-zero store"), "{file}: {}", cj.out);
        assert_eq!(parsed, want_parse as u64, "{file}");
    }
}

#[cfg(unix)]
fn replace_symlink(target: &str, link: &Path, tmp: &Path) {
    let _ = fs::remove_file(tmp);
    std::os::unix::fs::symlink(target, tmp).expect("create temp symlink");
    fs::rename(tmp, link).expect("replace symlink");
}

#[cfg(unix)]
#[test]
fn concurrent_symlink_swap_never_mixes_full_and_short_outcomes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let full_helper =
        "edition \"2027\"\nfn step(x: &mut u32, y: &mut u32) {\n  y += x\n  y += 1\n}\n";
    let short_helper =
        "edition \"2027\"\nfn step(x: &mut u32, y: &mut u32) {\n  y += x\n  burn x\n}\n";
    let bank = "edition \"2027\"\nimport \"helper.rc\" as h\nx: u32\ny: u32\nfn main() {\n  cant h::step(&mut x, &mut y)\n}\n";
    let manifest = "[package]\nname = 'swap'\nversion = '1'\n[energy]\nbudgets = 'limits'\n";
    let tree = Tree::new(
        "check-snap-swap",
        &[
            ("leaf/config/energy.budgets", ""),
            ("leaf/full-helper.rc", full_helper),
            ("leaf/short-helper.rc", short_helper),
            (
                "leaf/full.rc",
                &bank.replace("\"helper.rc\"", "\"full-helper.rc\""),
            ),
            (
                "leaf/short.rc",
                &bank.replace("\"helper.rc\"", "\"short-helper.rc\""),
            ),
            (
                "leaf/limits",
                "full.rc main data<=1\nshort.rc main data<=2\n",
            ),
            ("dir/full/recant.toml", manifest),
            ("dir/full/limits", "bank.rc main data<=1\n"),
            ("dir/full/helper.rc", full_helper),
            ("dir/full/bank.rc", bank),
            ("dir/short/recant.toml", manifest),
            ("dir/short/limits", "bank.rc main data<=2\n"),
            ("dir/short/helper.rc", short_helper),
            ("dir/short/bank.rc", bank),
        ],
    );
    let d = tree.path();

    struct SwapCase<'a> {
        work: &'a Path,
        link: &'a Path,
        tmp: &'a Path,
        first: &'static str,
        second: &'static str,
        args: &'a [&'a str],
        want_file: &'a str,
        full_marker: &'a str,
        short_marker: &'a str,
        program_marker: Option<&'a str>,
    }

    let run_swapped = |case: SwapCase<'_>| {
        replace_symlink(case.first, case.link, case.tmp);
        let stop = Arc::new(AtomicBool::new(false));
        let swaps = Arc::new(AtomicUsize::new(0));
        let stop_t = Arc::clone(&stop);
        let swaps_t = Arc::clone(&swaps);
        let link_t = case.link.to_path_buf();
        let tmp_t = case.tmp.to_path_buf();
        let first = case.first;
        let second = case.second;
        let flipper = std::thread::spawn(recant_meter::carry(move || {
            let mut flip = true;
            while !stop_t.load(Ordering::Relaxed) {
                replace_symlink(if flip { second } else { first }, &link_t, &tmp_t);
                flip = !flip;
                swaps_t.fetch_add(1, Ordering::Relaxed);
                std::thread::yield_now();
            }
        }));
        while swaps.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        for _ in 0..16 {
            let mut r = recant_in(case.work, case.args);
            if matches!(r.code, Exit::Usage | Exit::Io) && r.out.is_empty() {
                r = recant_in(case.work, case.args);
            }
            assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
            assert!(r.out.contains("\"ok\":false"), "{}", r.out);
            assert!(r.out.contains(case.want_file), "{}", r.out);
            if let Some(prog) = case.program_marker {
                assert!(r.out.contains(prog), "{}", r.out);
            }
            let is_full = r.out.contains(case.full_marker)
                && r.out.contains("\"diagnostics\":[]")
                && r.out.contains("\"worst\":{\"data\":2,\"erased_bits\":0,")
                && r.out.contains("\"refusals\":[{\"code\":\"R-NRG-003\"");
            let is_short = r.out.contains(case.short_marker)
                && r.out
                    .contains("contains a burn/unburn instruction (--zero-burn)")
                && r.out.contains("\"worst\":{\"data\":1,\"erased_bits\":32,")
                && r.out.contains("\"refusals\":[]");
            assert!(is_full ^ is_short, "mixed or unexpected verdict: {r:?}");
        }
        stop.store(true, Ordering::Relaxed);
        flipper.join().expect("flipper thread");
        assert!(swaps.load(Ordering::Relaxed) > 0);
    };

    let leaf_dir = d.join("leaf");
    run_swapped(SwapCase {
        work: &leaf_dir,
        link: &leaf_dir.join("bank.rc"),
        tmp: &leaf_dir.join(".bank-swap"),
        first: "full.rc",
        second: "short.rc",
        args: &[
            "check",
            "bank.rc",
            "--zero-burn",
            "--budgets",
            "limits",
            "--json",
        ],
        want_file: "\"file\":\"bank.rc\"",
        full_marker: "\"program\":\"full.rc\"",
        short_marker: "\"program\":\"short.rc\"",
        program_marker: None,
    });

    let dir_root = d.join("dir");
    run_swapped(SwapCase {
        work: &dir_root,
        link: &dir_root.join("current"),
        tmp: &dir_root.join(".current-swap"),
        first: "full",
        second: "short",
        args: &["check", "current/bank.rc", "--zero-burn", "--json"],
        want_file: "\"file\":\"current/bank.rc\"",
        full_marker: "/full/limits\"",
        short_marker: "/short/limits\"",
        program_marker: Some("\"program\":\"bank.rc\""),
    });
}
