use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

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

fn json(r: &Ran, assertions: &str) {
    let mut tool = Command::new("python3")
        .args(["-I", "-m", "json.tool"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    tool.stdin
        .take()
        .unwrap()
        .write_all(r.out.as_bytes())
        .unwrap();
    assert!(tool.wait().unwrap().success(), "{r:?}");
    let script = format!(
        "import sys, json\ns=json.loads(sys.argv[1])\nassert s['schema']=='recant.build.v1'\n\
         assert sum(s['families'].values())==s['instructions']\n\
         assert s['burn_instructions']==s['families']['burn']\n{assertions}"
    );
    let out = Command::new("python3")
        .args(["-I", "-c", &script, &r.out])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    json(&r, "assert s['ok'] and s['msize']==7, s['msize']");
    let r = recant(&["build", path(&t), "--msize", "6"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err
            .contains("--msize 6 is below the declared array memory size 7"),
        "{r:?}"
    );
    let r = recant(&["build", path(&t), "--msize", "7", "--json"]);
    json(&r, "assert s['ok'] and s['msize']==7");
    let r = recant(&["build", path(&t), "--msize", "32", "--json"]);
    json(&r, "assert s['ok'] and s['msize']==32");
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
    json(
        &r,
        "assert s['ok'] and s['out'] is None and s['opt'] is False\n\
         assert s['vars']==s['registers']+s['spills'] and s['zero_burn']\nassert 'main_b0:' in s['asm']",
    );
    let out = Temp::new("build-v2-json.s");
    let r = recant(&["build", path(&t), "--json", "--opt", "-o", path(&out)]);
    json(
        &r,
        &format!(
            "assert s['ok'] and s['opt'] and s['asm'] is None\nassert s['out']=={:?}",
            path(&out)
        ),
    );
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
    json(
        &r,
        "assert not s['ok'] and not s['zero_burn']\nassert s['burn_instructions']>=1 and s['asm'] is None",
    );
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
