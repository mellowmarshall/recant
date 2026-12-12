use crate::args::CheckCmd;
use crate::check_gate::{diagnose, gate};
use crate::sarif::OutputFormat;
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

const BROKEN_FILTER: &str = "edition \"2027\"\nfn accumulate(v0: &i32) {\n  out += missing\n}\n";

const BANK_EXTERNAL: &str = "\
edition \"2027\"
import \"filter.rc\" as filter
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
#[budget(erased_bits <= 0)]
fn main()
  ensures acc == old(acc) + x0 * H[15] + x1 * H[14] + x2 * H[13] + x3 * H[12] + x4 * H[11] + x5 * H[10] + x6 * H[9] + x7 * H[8] + x8 * H[7] + x9 * H[6] + x10 * H[5] + x11 * H[4] + x12 * H[3] + x13 * H[2] + x14 * H[1] + x15 * H[0]
{
  cant filter::accumulate(&x0, &x1, &x2, &x3, &x4, &x5, &x6, &x7, &x8, &x9, &x10, &x11, &x12, &x13, &x14, &x15, &mut acc)
}
// run: { x0 = -11400, x1 = -2700, x2 = -7800, x3 = 900, x4 = -4200, x5 = -9300, x6 = -600, x7 = -5700, x8 = 3000, x9 = -2100, x10 = -7200, x11 = 1500, x12 = -3600, x13 = 5100, x14 = 0, x15 = -5100 } -> { x0 = -11400, x1 = -2700, x2 = -7800, x3 = 900, x4 = -4200, x5 = -9300, x6 = -600, x7 = -5700, x8 = 3000, x9 = -2100, x10 = -7200, x11 = 1500, x12 = -3600, x13 = 5100, x14 = 0, x15 = -5100, acc = -55950000 } with fuel 256 with budget 256
";

const LIB_IMPORTER: &str = "\
edition \"2027\"
import \"filter.rc\" as filter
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
fn run_fir()
  ensures acc == old(acc) + x0 * H[15] + x1 * H[14] + x2 * H[13] + x3 * H[12] + x4 * H[11] + x5 * H[10] + x6 * H[9] + x7 * H[8] + x8 * H[7] + x9 * H[6] + x10 * H[5] + x11 * H[4] + x12 * H[3] + x13 * H[2] + x14 * H[1] + x15 * H[0]
{
  cant filter::accumulate(&x0, &x1, &x2, &x3, &x4, &x5, &x6, &x7, &x8, &x9, &x10, &x11, &x12, &x13, &x14, &x15, &mut acc)
}
";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "recant-check-snap-{}-{n}-{tag}",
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

fn check_cmd(budgets: Option<String>, prove: bool, library: bool, zero_burn: bool) -> CheckCmd {
    CheckCmd {
        files: Vec::new(),
        format: OutputFormat::Json,
        prove,
        explain: false,
        budgets,
        params: None,
        library,
        fail_fast: false,
        zero_burn,
        stdin: false,
        stdin_filepath: None,
    }
}

#[test]
fn imported_fir_external_budget_and_proof_stay_on_one_snapshot() {
    let dir = Scratch::new("fir-ext");
    dir.write("config/energy.budgets", "");
    let filter = dir.write("filter.rc", FULL_FILTER);
    let bank = dir.write("bank.rc", BANK_EXTERNAL);
    let limits = dir.write("limits", "bank.rc main data<=15\n");
    let bank_s = bank.to_string_lossy().into_owned();
    let limits_s = limits.to_string_lossy().into_owned();
    let cmd = check_cmd(Some(limits_s.clone()), true, false, true);

    let d_full = diagnose(&cmd, &bank_s, BANK_EXTERNAL, false).expect("diagnose full");
    assert!(d_full.ds.is_empty(), "{:?}", d_full.ds);
    fs::write(&filter, SHORT_FILTER).expect("replace with short");
    let g_full = gate(&cmd, &bank_s, BANK_EXTERNAL, &d_full).expect("gate full");
    assert!(!g_full.ok);
    let b_full = g_full.budgets.as_ref().expect("budgets");
    assert_eq!(b_full.entries[0].worst.expect("worst").0[0], 16);
    assert!(!b_full.refusals.is_empty());
    let p_full = g_full.proofs.as_ref().expect("proofs");
    assert_eq!(p_full.results[0].outcome, "proved");

    let d_short = diagnose(&cmd, &bank_s, BANK_EXTERNAL, false).expect("diagnose short");
    assert!(d_short.ds.is_empty(), "{:?}", d_short.ds);
    fs::write(&filter, FULL_FILTER).expect("replace with full");
    let g_short = gate(&cmd, &bank_s, BANK_EXTERNAL, &d_short).expect("gate short");
    assert!(!g_short.ok);
    let b_short = g_short.budgets.as_ref().expect("budgets");
    assert_eq!(b_short.entries[0].worst.expect("worst").0[0], 15);
    assert!(b_short.refusals.is_empty());
    let p_short = g_short.proofs.as_ref().expect("proofs");
    assert_eq!(p_short.results[0].outcome, "refuted");

    let d_fresh = diagnose(&cmd, &bank_s, BANK_EXTERNAL, false).expect("diagnose fresh full");
    let g_fresh = gate(&cmd, &bank_s, BANK_EXTERNAL, &d_fresh).expect("gate fresh full");
    assert!(!g_fresh.ok);
    assert_eq!(
        g_fresh.budgets.as_ref().expect("budgets").entries[0]
            .worst
            .expect("worst")
            .0[0],
        16
    );
    assert_eq!(
        g_fresh.proofs.as_ref().expect("proofs").results[0].outcome,
        "proved"
    );
}

#[test]
fn imported_fir_source_budget_and_proof_stay_on_one_snapshot() {
    let dir = Scratch::new("fir-src");
    let filter = dir.write("filter.rc", SHORT_FILTER);
    let src_budgeted = BANK_EXTERNAL.replace("erased_bits <= 0", "data <= 15");
    let bank = dir.write("bank.rc", &src_budgeted);
    let bank_s = bank.to_string_lossy().into_owned();
    let cmd = check_cmd(None, true, false, false);

    let d_short = diagnose(&cmd, &bank_s, &src_budgeted, false).expect("diagnose short");
    assert!(d_short.ds.is_empty(), "{:?}", d_short.ds);
    fs::write(&filter, FULL_FILTER).expect("replace with full");
    let g_short = gate(&cmd, &bank_s, &src_budgeted, &d_short).expect("gate short");
    assert!(!g_short.ok);
    assert_eq!(
        g_short.proofs.as_ref().expect("proofs").results[0].outcome,
        "refuted"
    );

    let d_full = diagnose(&cmd, &bank_s, &src_budgeted, false).expect("diagnose full");
    assert_eq!(d_full.ds.len(), 1, "{:?}", d_full.ds);
    fs::write(&filter, SHORT_FILTER).expect("replace with short");
    let g_full = gate(&cmd, &bank_s, &src_budgeted, &d_full).expect("gate full");
    assert!(!g_full.ok);
    assert_eq!(
        g_full.proofs.as_ref().expect("proofs").results[0].outcome,
        "proved"
    );
}

#[test]
fn broken_or_removed_import_between_diagnose_and_gate_keeps_initial_snapshot() {
    let dir = Scratch::new("fir-broken");
    dir.write("config/energy.budgets", "");
    let filter = dir.write("filter.rc", FULL_FILTER);
    let bank = dir.write("bank.rc", BANK_EXTERNAL);
    let limits = dir.write("limits", "bank.rc main data<=16\n");
    let bank_s = bank.to_string_lossy().into_owned();
    let limits_s = limits.to_string_lossy().into_owned();
    let mut cmd = check_cmd(Some(limits_s), true, false, true);
    cmd.stdin = true;
    cmd.stdin_filepath = Some(bank_s.clone());

    let d = diagnose(&cmd, &bank_s, BANK_EXTERNAL, true).expect("diagnose initial");
    assert!(d.ds.is_empty(), "{:?}", d.ds);
    fs::write(&filter, BROKEN_FILTER).expect("corrupt filter");
    let g = gate(&cmd, &bank_s, BANK_EXTERNAL, &d).expect("gate keeps snapshot");
    assert!(g.ok);
    assert_eq!(
        g.proofs.as_ref().expect("proofs").results[0].outcome,
        "proved"
    );

    let d_broken = diagnose(&cmd, &bank_s, BANK_EXTERNAL, true).expect("fresh sees broken");
    assert!(!d_broken.ds.is_empty());

    fs::write(&filter, FULL_FILTER).expect("restore filter");
    let lib = dir.write("lib_user.rc", LIB_IMPORTER);
    let lib_s = lib.to_string_lossy().into_owned();
    let lib_limits = dir.write("lib.limits", "lib_user.rc run_fir data<=16\n");
    let lib_cmd = check_cmd(
        Some(lib_limits.to_string_lossy().into_owned()),
        true,
        true,
        true,
    );
    let d_lib = diagnose(&lib_cmd, &lib_s, LIB_IMPORTER, false).expect("diagnose library");
    assert!(d_lib.library);
    assert!(d_lib.ds.is_empty(), "{:?}", d_lib.ds);
    fs::remove_file(&filter).expect("remove filter");
    assert!(!dir.path().join("filter.rc").exists());
    let g_lib = gate(&lib_cmd, &lib_s, LIB_IMPORTER, &d_lib).expect("gate library snapshot");
    assert!(g_lib.ok);
    assert_eq!(
        g_lib.proofs.as_ref().expect("proofs").results[0].outcome,
        "proved"
    );

    let d_missing = diagnose(&lib_cmd, &lib_s, LIB_IMPORTER, false).expect("fresh sees missing");
    assert!(!d_missing.ds.is_empty());
}
