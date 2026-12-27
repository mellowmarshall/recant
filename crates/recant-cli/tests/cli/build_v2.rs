use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::path::PathBuf;

const ARRAYS: &str = "edition \"2027\"

arr: [u32; 4]
total: u32

fn main() {
  local scratch: [u32; 3] {
    scratch[1] += 3
    arr[1] += 5
    total += arr[1]
    scratch[1] -= 3
  } delocal scratch
}
";

const RAW: &str = "i t\nprocedure main\n  t <=> m[i]\n";
const BURN: &str = "x\ny\nprocedure main\n  x += 1;\n  burn x\n";
const CLEAN: &str = "x\nprocedure main\n  x += 1\n";

fn showcase(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(name)
        .display()
        .to_string()
}

fn assembles(asm: &str) {
    recant_emu::asm::assemble(asm).unwrap_or_else(|e| panic!("{e:?}\n{asm}"));
}

fn json_of(r: &Ran) -> Json {
    let s = parse(&r.out);
    assert_eq!(s.field("schema").as_str(), "recant.build.v1", "{r:?}");
    let fams = s.field("families").as_obj();
    let total: i64 = fams.values().map(Json::as_i64).sum();
    assert_eq!(total, s.field("instructions").as_i64(), "{s:?}");
    assert_eq!(
        s.field("burn_instructions").as_i64(),
        s.field("families").field("burn").as_i64(),
        "{s:?}"
    );
    s
}

fn path(t: &Temp) -> &str {
    t.path().to_str().unwrap()
}

#[test]
fn build_infers_msize_from_declared_and_local_arrays() {
    let r = recant(&["build", &showcase("cipher_showcase.rc")]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    assembles(&r.out);
    let t = Temp::with("build-v2-arrays.rc", ARRAYS);
    let r = recant(&["build", path(&t), "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s = json_of(&r);
    assert!(s.field("ok").as_bool() && s.field("msize").as_i64() == 7);
    let r = recant(&["build", path(&t), "--msize", "6"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err
            .contains("--msize 6 is below the declared array memory size 7"),
        "{r:?}"
    );
    let r = recant(&["build", path(&t), "--msize", "7", "--json"]);
    let s = json_of(&r);
    assert!(s.field("ok").as_bool() && s.field("msize").as_i64() == 7);
    let r = recant(&["build", path(&t), "--msize", "32", "--json"]);
    let s = json_of(&r);
    assert!(s.field("ok").as_bool() && s.field("msize").as_i64() == 32);
}

#[test]
fn build_raw_memory_still_needs_msize() {
    let t = Temp::with("build-v2-raw.rc", RAW);
    let r = recant(&["build", path(&t)]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    assert!(r.err.contains("give its size with --msize N"), "{r:?}");
    let r = recant(&["build", path(&t), "--msize", "4"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assembles(&r.out);
}

#[test]
fn build_stats_keep_stdout_assembly() {
    let t = Temp::with("build-v2-stats.rc", ARRAYS);
    let r = recant(&["build", path(&t), "--stats"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assembles(&r.out);
    assert!(
        r.err.contains("instructions,") && r.err.contains("msize 7"),
        "{r:?}"
    );
    assert!(r.err.contains("families: alu "), "{r:?}");
    assert!(r.err.contains("zero-burn: yes"), "{r:?}");
    let out = Temp::new("build-v2-stats.s");
    let r = recant(&["build", path(&t), "--stats", "-o", path(&out)]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.contains("families: alu ") && r.err.is_empty(),
        "{r:?}"
    );
    assembles(&std::fs::read_to_string(out.path()).unwrap());
}

#[test]
fn build_json_with_and_without_out() {
    let t = Temp::with("build-v2-json.rc", ARRAYS);
    let r = recant(&["build", path(&t), "--json", "--stats"]);
    let s = json_of(&r);
    assert!(s.field("ok").as_bool() && s.field("out").is_null() && !s.field("opt").as_bool());
    assert_eq!(
        s.field("vars").as_i64(),
        s.field("registers").as_i64() + s.field("spills").as_i64()
    );
    assert!(s.field("zero_burn").as_bool());
    assert!(s.field("asm").as_str().contains("main_b0:"));
    let out = Temp::new("build-v2-json.s");
    let r = recant(&["build", path(&t), "--json", "--opt", "-o", path(&out)]);
    let s = json_of(&r);
    assert!(s.field("ok").as_bool() && s.field("opt").as_bool() && s.field("asm").is_null());
    assert_eq!(s.field("out").as_str(), path(&out));
    assembles(&std::fs::read_to_string(out.path()).unwrap());
}

#[test]
fn build_zero_burn_gate() {
    let clean = Temp::with("build-v2-clean.rc", CLEAN);
    let r = recant(&["build", path(&clean), "--zero-burn"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assembles(&r.out);
    let burn = Temp::with("build-v2-burn.rc", BURN);
    let out = Temp::new("build-v2-burn.s");
    let r = recant(&["build", path(&burn), "--zero-burn", "-o", path(&out)]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    assert!(r.err.contains("--zero-burn failed"), "{r:?}");
    assert!(!out.path().exists());
    let r = recant(&["build", path(&burn), "--zero-burn", "--opt", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let s = json_of(&r);
    assert!(!s.field("ok").as_bool() && !s.field("zero_burn").as_bool());
    assert!(s.field("burn_instructions").as_i64() >= 1 && s.field("asm").is_null());
    let r = recant(&[
        "build",
        path(&burn),
        "--zero-burn",
        "--json",
        "-o",
        path(&out),
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(!out.path().exists());
}

#[test]
fn build_v2_flags_are_checked() {
    let t = Temp::with("build-v2-flags.rc", CLEAN);
    for args in [
        ["--stats", "--stats"],
        ["--json", "--json"],
        ["--zero-burn", "--zero-burn"],
    ] {
        let r = recant(&["build", path(&t), args[0], args[1]]);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.err.contains("given twice"), "{r:?}");
    }
    let r = recant(&["build", path(&t), "--zerob"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
}
