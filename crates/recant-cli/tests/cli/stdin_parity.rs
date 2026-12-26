use crate::stdin_cache_guards::{CLEAN_2027, PARAMS_1MHZ, Res, Tree};
use crate::support::{Temp, no_tools, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const CLEAN: &str = "x\nprocedure main\n  x += 1\n";
const SIMPLE: &str = "// run: [1] -> [2]\nedition \"2027\"\nx: u32\nfn main() { x += 1 }\n";
const ARRAY: &str = "edition \"2027\"\na: [u32; 4]\nfn main() { a[2] += 9 }\n";
const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const BURN_BUILD: &str = "x\ny\nprocedure main\n  x += 1;\n  burn x\n";
const BURN_2027: &str = "edition \"2027\"\nx: u32\nfn main() { burn x }\n";
const BROKEN: &str = "x\nprocedure main\n  x += \n";
const DEP_MAN: &str = "[package]\nname = 'd'\nversion = '1'\n[dependencies]\ndep = 'vendor/dep'\n";
const LIB: &str = "edition \"2027\"\nconst K: u32 = 2\nstruct Pair {\n  a: u32,\n  b: u32,\n}\n\
                   fn bump(v: &mut u32) { v += K }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\np: lib::Pair\n\
                        fn main() { cant lib::bump(&mut p.a) }\n";
const BUDGETED: &str = "edition \"2027\"\nx: u32\n#[budget(data <= 0)]\nfn main() { x += 1 }\n";
const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

#[track_caller]
fn has(r: &Res, want: &str) {
    for w in want.split('|') {
        assert!(r.out.contains(w), "{w}: {}", r.out);
    }
}

fn parity(t: &Tree, sub: &str, file: &str, src: &str, sets: &str) {
    for flags in sets.split('|') {
        let f = t.go(&format!("{sub} {file} {flags}"));
        let s = t.run(&format!("{sub} - --stdin-filepath {file} {flags}"), src);
        assert_eq!(s.ok(), f.ok(), "{sub} {file} {flags}");
    }
}

fn run_e(t: &Tree, args: &str, input: &str, k: &str, v: &Path) -> Res {
    let argv: Vec<&str> = args.split_whitespace().collect();
    t.env(&argv, Some(input.as_bytes()), &[(k, v)])
}

fn metered(t: &Tree, args: &str, input: &str) -> (Res, u64) {
    let m = Temp::new("stdin-meter");
    let r = run_e(t, args, input, "RECANT_METER_OUT", m.path());
    let w = recant_meter::read_work(&fs::read_to_string(m.path()).expect("m")).expect("w");
    (r, w.get(recant_meter::Unit::Parse))
}

fn strip_timing(s: &str) -> String {
    let cut = |t: &str, pat: &str, stop: &[char]| -> String {
        let mut it = t.split(pat);
        let mut out = it.next().unwrap_or("").to_owned();
        let k = usize::from(stop == ['}']);
        it.for_each(|x| out.push_str(x.find(stop).map_or("", |i| &x[i + k..])));
        out
    };
    let a = cut(s, ",\"timing\":{", &['}']);
    cut(&a, ",\"speedup\":", &['}', ','])
}

#[test]
fn mir_build_and_bindgen_stdin_parity_zero_burn_and_budgets() {
    let man = format!("{DEP_MAN}[energy]\nbudgets = 'p.budgets'\n");
    let dep = "edition \"2027\"\nimport \"dep/lib.rc\" as dep\narr: [u32; 4]\nfn main() {\n  \
               local s: [u32; 2] {\n    arr[0] += dep::K\n    s[0] += 1\n    s[0] -= 1\n  \
               } delocal s\n}\n";
    let cc = "edition \"2027\"\nconst N: u32 = 3\nx: u32\nfn main() { x += N }\n";
    let bdep = "edition \"2027\"\nimport \"dep/lib.rc\" as dep\n\
                const N: u32 = dep::K\nx: u32\nfn main() { x += N }\n";
    let t = Tree::new("mir-build-bg");
    t.put(&[("c.rc", CLEAN), ("cc.rc", cc), ("arr.rc", ARRAY)]);
    t.put(&[("proj/recant.toml", &man), ("proj/b.rc", bdep)]);
    t.put(&[("proj/vendor/dep/src/lib.rc", LIB), ("proj/main.rc", dep)]);
    t.w("tight.budgets", "v.rc main data<=0\n");
    t.w("loose.budgets", "v.rc main data<=9\n");
    t.w("proj/p.budgets", "src/v.rc main data<=0\n");
    let ms = "|--opt|--dot|--json|--proc main|--stats --json|--callgraph|--invert|--zero-burn";
    parity(&t, "mir", "cc.rc", cc, ms);
    assert!(t.ok("mir - -o o.txt", cc).is_empty() && t.read("o.txt") == t.go("mir cc.rc").ok());
    t.w("o.txt", "keep\n");
    let mr = t.run("mir - --zero-burn -o o.txt", BURN);
    mr.says(Exit::Diagnostics, "recant: error: --zero-burn failed: -");
    assert_eq!(t.read("o.txt"), "keep\n");
    let md = t.run("mir - --stdin-filepath proj/v.rc --stats --json", dep);
    assert_eq!(md.ok(), t.go("mir proj/main.rc --stats --json").ok());
    assert!(md.out.contains("\"memory\":6"));
    for (file, src) in [("c.rc", CLEAN), ("arr.rc", ARRAY)] {
        for flags in "|--opt|--msize 32|--stats|--json".split('|') {
            let f = t.go(&format!("build {file} {flags}"));
            let s = t.run(&format!("build - {flags}"), src);
            assert_eq!(s.code, Some(Exit::Ok as i32));
            assert_eq!(s.out, f.out.replace(file, "-"));
            assert_eq!(s.err, f.err.replace(file, "-"));
        }
    }
    recant_emu::asm::assemble(&t.ok("build -", CLEAN)).expect("asm");
    t.w("o.s", "keep\n");
    let bmsg = "recant: error: --zero-burn failed: compiled program contains 2 burn ";
    let br = t.run("build - --zero-burn -o o.s", BURN_BUILD);
    br.says(Exit::Diagnostics, bmsg);
    assert_eq!(t.read("o.s"), "keep\n");
    let bj = t.run("build - --zero-burn --json", BURN_BUILD);
    let want = "\"burn_instructions\":2,\"zero_burn\":false,\"asm\":null}";
    assert!(bj.out.contains(want));
    let tb = "build - --stdin-filepath v.rc --budgets tight.budgets";
    let pb = "build - --stdin-filepath proj/src/v.rc";
    for (c, s) in [(tb, CLEAN), ("build -", BUDGETED), (pb, CLEAN)] {
        assert!(t.run(c, s).err.contains("R-NRG-003"), "{c}");
    }
    let oc = "build - --stdin-filepath proj/src/v.rc --budgets loose.budgets";
    let (pr, asm) = (t.run(oc, CLEAN), t.ok("build -", CLEAN));
    assert!(pr.code == Some(Exit::Ok as i32) && pr.out == asm);
    for lang in "c rust py cpp go ts js".split_whitespace() {
        let fr = t.go(&format!("bindgen cc.rc --lang {lang}"));
        assert_eq!(t.ok(&format!("bindgen - --lang {lang}"), cc), fr.ok());
    }
    let f0 = t.go("bindgen cc.rc --lang c --consts --json");
    let fw = f0.ok().replace("cc.rc", "-");
    assert_eq!(t.ok("bindgen - --lang c --consts --json", cc), fw);
    assert_eq!(t.ok("bindgen - --lang c --out out.h", cc), "");
    assert_eq!(t.ok("bindgen - --lang c --out out.h --check", cc), "");
    t.w("out.h", "stale\n");
    let dr = t.run("bindgen - --lang c --out out.h --check --diff", cc);
    assert!(dr.out.contains("--- a/out.h"));
    let zb = "bindgen - --lang c --zero-burn --out no.h --stdin-filepath s/v.rc";
    let zm = "recant: error: --zero-burn failed: s/v.rc";
    t.run(zb, BURN).says(Exit::Diagnostics, zm);
    assert!(!t.p("no.h").exists());
    let zbj = t.run("bindgen - --lang c --zero-burn --json", BURN);
    has(&zbj, "\"ok\":false|\"status\":\"refused\"");
    let df = t.go("bindgen proj/b.rc --lang c --consts --json");
    let dc = "bindgen - --lang c --consts --json --stdin-filepath proj/v.rc";
    let dw = df.ok().replace("proj/b.rc", "proj/v.rc");
    assert!(t.ok(dc, bdep) == dw && df.out.contains("\"consts\":1"));
}

#[test]
fn bindgen_stdin_overwrite_guard_and_literal_dash() {
    let t = Tree::new("ow-dash");
    t.put(&[("b.rc", CLEAN_2027), ("-", SIMPLE)]);
    t.w("flat.vec", "// run: [1] -> [2]\n");
    fs::hard_link(t.p("b.rc"), t.p("link.rc")).expect("hard link");
    let abs_v = t.p("v.rc").to_string_lossy().into_owned();
    let msg_b = "recant: --out must not replace the input file";
    let bad = Some(INVALID_UTF8);
    let bg_p = format!("b.rc:b.rc|b.rc:./b.rc|b.rc:link.rc|v.rc:v.rc|v.rc:./v.rc|v.rc:{abs_v}");
    for pair in bg_p.split('|') {
        let (fp, out) = pair.split_once(':').expect("pair");
        let cmd = format!("bindgen - --lang c --stdin-filepath {fp} --out {out}");
        t.in_(&cmd, bad).says(Exit::Usage, msg_b);
    }
    let gl = t.in_("bindgen --lang c --out - -- -", bad);
    gl.says(Exit::Usage, msg_b);
    for sub in ["build", "mir"] {
        for pair in "b.rc:b.rc|b.rc:./b.rc|b.rc:link.rc|v.rc:v.rc".split('|') {
            let (fp, out) = pair.split_once(':').expect("pair");
            let want = format!("recant: `-o {out}` would overwrite the input");
            let cmd = format!("{sub} - --stdin-filepath {fp} -o {out}");
            t.in_(&cmd, bad).says(Exit::Usage, &want);
        }
        let r = t.in_(&format!("{sub} -o - -- -"), bad);
        r.says(Exit::Usage, "recant: `-o -` would");
    }
    let sb = "bench - --stdin-filepath v.rc --save-baseline ./v.rc";
    let sb_w = "recant: `--save-baseline ./v.rc` would overwrite";
    t.in_(sb, None).says(Exit::Usage, sb_w);
    assert!(t.read("b.rc") == CLEAN_2027 && !t.p("v.rc").exists());
    let dc = fs::canonicalize(t.p("-")).unwrap_or_else(|_| t.p("-"));
    let db = format!("{} main data<=100\n", dc.display());
    t.w("dash.budgets", &db);
    let lit = "bindgen --lang c -- -|build --json -- -|mir --json -- -|check --json -- -\
               |run -- -|cost --summary -- -|profile --json -- -|analyze --json -- -\
               |bench --iterations 1 --warmup 0 --json -- -|fuzz --iterations 4 --engine mir -- -\
               |debug --commands step;status -- -|diff --json -- - -\
               |harness --vectors flat.vec --budgets dash.budgets --json -- -|test --json -- -";
    for cmd in lit.split('|') {
        t.in_(cmd, None).ok();
    }
    assert!(t.ok("debug -- -", "step\nstatus\n").contains("x: 0 -> 1"));
    for sub in ["doc", "lint"] {
        let r = t.in_(&format!("{sub} -- -"), None);
        r.says(Exit::Usage, "recant: -: expected a .rc file");
    }
    assert_eq!(t.ok("build - -o -", CLEAN_2027), "");
    assert!(t.read("-").contains("main_b0:"));
}

#[test]
fn check_and_lint_stdin_parity_formats_and_mixed_inputs() {
    let fix = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y\n  x -= y\n\
               }\n// run: [7, 3] -> [7, 3]\n";
    let mix = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y - y\n}\n";
    let imp_l = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\n\
                 fn main() {\n  x += lib::K\n  x += 0\n}\n";
    let t = Tree::new("check-lint");
    t.put(&[("bad.rc", BROKEN), ("file.rc", fix), ("ro.rc", fix)]);
    t.w("dir/lib.rc", LIB);
    t.w("tight.budgets", "v.rc main data<=0\n");
    t.w("recant.toml", "[package]\nname = 'p'\nversion = '1'\n");
    assert_eq!(t.ok("check --json -", CLEAN), "[]\n");
    let cs = t.ok("check - --format sarif", CLEAN);
    assert!(cs.contains("\"results\":[]"));
    let (cs1, ls) = ("check --format sarif -", "lint - --format sarif");
    let bc = "check - --stdin-filepath v.rc --budgets tight.budgets --json";
    let li = "lint - --stdin-filepath dir/v.rc --json";
    let lm = "lint file.rc - --json";
    for (cmd, src, want) in [
        ("check - --json", BROKEN, "R-SYN-001\"|\"line\":3"),
        (cs1, BROKEN, "\"ruleId\":\"R-SYN-001\"|\"uri\":\"-\""),
        (bc, CLEAN, "\"program\":\"v.rc\"|R-NRG-003"),
        ("lint - --json", fix, "LINT-007\"|\"code\":\"LINT-008\""),
        (ls, fix, "\"ruleId\":\"LINT-007\"|\"uri\":\"-\""),
        (li, imp_l, "\"file\":\"dir/v.rc\"|LINT-007"),
        (lm, mix, "\"files\":2|\"file\":\"file.rc\""),
    ] {
        has(&t.run(cmd, src), want);
    }
    assert!(t.run("check - --zero-burn", BURN).err.contains("R-NRG-003"));
    let lib_s = "a b\n\nprocedure step\n  a += b\n";
    assert_eq!(t.ok("check --library -", lib_s), "");
    let denied = "edition \"2027\"\nx: u32\n#[deny(thermodynamic_loss)]\nfn main() { x += 1 }\n";
    let cd = t.run("check -", denied);
    assert!(cd.err.contains("R-NRG-004") && cd.err.contains("not verifiable from stdin"));
    assert_eq!(t.ok("check - --stdin-filepath dir/v.rc", IMPORTER), "");
    let ff = t.in_("check bad.rc - --fail-fast", Some(INVALID_UTF8));
    assert!(ff.out == "Checked 1 file: 0 ok, 1 failed (1 skipped)\n" && !ff.err.contains("stdin"));
    assert!(t.ok("lint - --json", CLEAN).contains("\"lints\":[]"));
    let ld = t.run("lint --diff -", mix);
    assert!(ld.out.starts_with("--- a/-\n+++ b/-\n") && ld.err.contains("LINT-025"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro = t.p("ro.rc");
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o444)).expect("ro");
        if fs::OpenOptions::new().write(true).open(&ro).is_err() {
            assert_eq!(t.go("lint --fix ro.rc").code, Some(Exit::Io as i32));
            assert_eq!(t.read("ro.rc"), fix);
        }
    }
}

#[test]
fn run_and_debug_stdin_parity_imports_and_layout() {
    let dep = "edition \"2027\"\nimport \"dep/lib.rc\" as dep\np: dep::Pair\n\
               fn main() { cant dep::bump(&mut p.a) }\n";
    let edge = "edition \"2027\"\nstruct Pair { v: u32 }\nx: u32\n\
                fn f<const N: u32>() {\n  local a: [Pair; N] {} delocal a\n}\n\
                fn main() { x += 5 }\n";
    let t = Tree::new("run-debug");
    t.put(&[("clean.rc", CLEAN_2027), ("arr.rc", ARRAY)]);
    t.put(&[("edge.rc", edge), ("recant.toml", DEP_MAN)]);
    t.put(&[("vendor/dep/src/lib.rc", LIB), ("main.rc", dep)]);
    t.w("cmds.dbg", "step\nstatus\nwhere\n");
    let rs = "|--engine emu|--engine both --round-trip --json|--backward --store 1\
              |--opt|--set x=5 --named --json|--trace --trace-limit 5 --json";
    parity(&t, "run", "clean.rc", CLEAN_2027, rs);
    parity(&t, "run", "arr.rc", ARRAY, "--set a[2]=1 --named --json");
    let (mf, fp) = metered(&t, "run main.rc --set p.a=4 --named", "");
    let (ms, sp) = metered(&t, "run - --stdin-filepath v.rc --set p.a=4 --named", dep);
    let wp = (dep.len() + LIB.len()) as u64;
    assert_eq!((ms.ok(), fp, sp), (mf.ok(), wp, wp));
    let ds = "--script cmds.dbg --json|--opt --zero-burn --commands step;status";
    parity(&t, "debug", "clean.rc", CLEAN_2027, ds);
    let ef = "--named --json --commands status";
    parity(&t, "debug", "edge.rc", edge, ef);
}

#[test]
fn cost_profile_and_analyze_stdin_parity_lift_and_apis() {
    use recant_cli::args::{EnergyOpts, Engine, RunOpts};
    use recant_cli::{analyze, args_cost, cost, profile};
    let man = "[package]\nname = 'p'\nversion = '1'\n\
               [energy]\nbudgets = 'p.budgets'\nparams = '../one.params'\n";
    let t = Tree::new("cpa");
    t.put(&[("clean.rc", CLEAN_2027), ("one.params", PARAMS_1MHZ)]);
    t.put(&[("proj/recant.toml", man), ("bad/main.rc", CLEAN_2027)]);
    t.w("proj/p.budgets", "src/v.rc main data<=0\n");
    t.w("bad/recant.toml", "[unknown]\n");
    t.w("bad/bad.ll", "not llvm\n");
    let cj = t.run("cost - --json", CLEAN_2027);
    assert!(cj.ok().contains("\"program\":\"-\"") && cj.out.contains("\"data\":1"));
    let cm = t.ok("cost - --markdown", CLEAN_2027);
    assert!(cm.starts_with("## Cost: `-`"));
    let zb = t.run("cost - --zero-burn --summary", BURN);
    let cb = t.run("cost - --summary", BUDGETED);
    assert!(zb.out.contains("R-NRG-003") && cb.out.contains("R-NRG-003"));
    let pc = t.run("cost - --stdin-filepath proj/src/v.rc --json", CLEAN);
    has(&pc, "stage2-1MHz|R-NRG-003");
    let ps = "--json|--set x=5 --json|--energy --params one.params --json";
    let as_ = "--json|--set x=5 --json|--params one.params --json";
    parity(&t, "profile", "clean.rc", CLEAN_2027, ps);
    parity(&t, "analyze", "clean.rc", CLEAN_2027, as_);
    let ir = crate::analyze_lifted::kernels_ir(0);
    t.w("k.ll", ir);
    let lifts = "cost|--lift kernels::chacha20::rounds --summary\n\
                 profile|--lift kernels::qr --json\n\
                 analyze|--lift kernels::qr --cmos-ops 12 --json";
    for row in lifts.lines() {
        let (sub, fl) = row.split_once('|').expect("row");
        parity(&t, sub, "k.ll", ir, fl);
    }
    let opts = RunOpts {
        engine: Engine::Mir,
        backward: false,
        store: None,
        fuel: 1000,
        budget: 1000,
        steps: 1000,
    };
    let e = EnergyOpts {
        params: None,
        cmos_ops: None,
        cmos_rv32: None,
    };
    let disk = t.p("clean.rc");
    let src = (disk.to_str().expect("utf8"), CLEAN_2027);
    let a = analyze::command_src(src, None, false, (&opts, &[], &[]), true, &e, (false, true));
    let p = profile::command_src(src, None, &opts, (&[], &[]), (false, true, true), None);
    assert_eq!((a, p), (Ok(Exit::Ok), Ok(Exit::Ok)));
    let params = recant_energy::params::parse(PARAMS_1MHZ).expect("params");
    let f1 = t.p("bad/main.rc").to_string_lossy().into_owned();
    let mut cmd = args_cost::parse(vec![f1], 0, &|_| None).expect("cmd");
    assert_eq!(cost::command(&cmd, &params), Err(Exit::Diagnostics));
    cmd.file = t.p("bad/bad.ll").to_string_lossy().into_owned();
    cmd.lift = Some("f".into());
    assert_eq!(cost::command(&cmd, &params), Err(Exit::Compile));
}

#[test]
fn bench_fuzz_harness_and_diff_stdin_parity() {
    let buggy = "edition \"2027\"\nx: u32\ny: u32\n\
                 fn main()\n  ensures old(x) < 7\n{\n  x += y\n  x -= y\n}\n";
    let ct = "edition \"2027\"\nx: u32\nfn main() ensures x == old(x) + 1 { x += 1 }\n";
    let tgt = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n  x += 2\n}\n";
    let nv = "// run: { p.a = 1, p.b = 2 } -> { p.a = 3, p.b = 2 }\n";
    let t = Tree::new("bfhd");
    t.put(&[("a.rc", CLEAN_2027), ("b.rc", tgt), ("dir/lib.rc", LIB)]);
    t.put(&[("burn.rc", BURN_2027), ("named.vec", nv)]);
    t.w("flat.vec", "// run: [0] -> [1]\n");
    t.w("v.budgets", "dir/v.rc main data<=100\n- main data<=100\n");
    let bs = "--iterations 2 --warmup 0 --json\
              |--iterations 2 --warmup 0 --compare-opt --zero-burn --json";
    for flags in bs.split('|') {
        let f = t.go(&format!("bench a.rc {flags}"));
        let cmd = format!("bench - --stdin-filepath a.rc {flags}");
        assert_eq!(strip_timing(&t.ok(&cmd, CLEAN_2027)), strip_timing(f.ok()));
    }
    let mds = "bench|-|--iterations|1|--warmup|0|--markdown|--stdin-filepath|dir/a\n## b.rc";
    let mda: Vec<&str> = mds.split('|').collect();
    let md = t.env(&mda, Some(CLEAN_2027.as_bytes()), &[]);
    assert!(md.ok().starts_with("## recant bench `dir/a\\n## b.rc`\n"));
    let fz = "--iterations 4 --engine mir --json";
    parity(&t, "fuzz", "a.rc", CLEAN_2027, fz);
    let fail = t.run("fuzz - --iterations 16 --engine mir", buggy);
    let out = &fail.out;
    let rl = out.lines().find(|l| l.starts_with("replay: ")).expect("r");
    let tail = rl.strip_prefix("replay: recant ").expect("prefix");
    let rep = t.run(&tail.replace('\'', ""), buggy);
    assert!(rep.out.contains("replay start store:"));
    let hc = "harness - --stdin-filepath dir/v.rc --vectors named.vec \
              --budgets v.budgets --zero-burn --json";
    let hr = t.run(hc, IMPORTER);
    assert!(hr.ok().contains("\"ok\":true") && hr.out.contains("\"candidate\":\"dir/v.rc\""));
    let hp_s = "harness - --vectors flat.vec --budgets v.budgets --prove --json";
    let hp = run_e(&t, hp_s, ct, "RECANT_TOOLS", &no_tools());
    has(&hp, "\"gate\":\"contracts\"|no Z3");
    for flags in "|--markdown|--json|--opt --json".split('|') {
        let ff = t.go(&format!("diff a.rc b.rc {flags}"));
        let c1 = format!("diff - b.rc --stdin-filepath a.rc {flags}");
        let c2 = format!("diff a.rc - --stdin-filepath b.rc {flags}");
        assert_eq!(t.ok(&c1, CLEAN_2027), ff.ok());
        assert_eq!(t.ok(&c2, tgt), ff.ok());
    }
    t.run("diff burn.rc - --zero-burn --json", CLEAN_2027).ok();
    let dz = t.run("diff a.rc - --zero-burn", BURN_2027);
    dz.says(Exit::Diagnostics, "recant: error: --zero-burn failed: -");
    let fwd = t.go("diff --json a.rc b.rc");
    let st = t.run("diff --json a.rc - --stdin-filepath a.rc", tgt);
    let fo = fwd.ok();
    let want = fo.replace("\"target\":\"b.rc\"", "\"target\":\"a.rc\"");
    assert!(st.ok() == want && st.out != t.go("diff --json a.rc a.rc").out);
    for bad in ["missing/../a.rc", "a.rc/"] {
        let r = t.go(&format!("diff --json a.rc {bad}"));
        r.says(Exit::Io, &format!("recant: {bad}:"));
    }
}

#[test]
fn doc_and_test_stdin_parity_overlay_and_fail_fast() {
    let doc_m = "//! D.\nedition \"2027\"\n/// X.\nx: u32\n/// M.\n///\n/// ```recant\n\
                 /// // run: [1] -> [2]\n/// edition \"2027\"\n/// x: u32\n\
                 /// fn main() { x += 1 }\n/// ```\nfn main() { x += 1 }\n";
    let stale = "//! S.\nedition \"2027\"\n/// S.\nconst STEP: u32 = 1\n";
    let cons = "//! C.\nedition \"2027\"\nimport \"library.rc\" as L\n/// R.\n\
                const RES: u32 = L::STEP\n/// X.\nx: u32\n/// M.\nfn main() { x += RES }\n";
    let lib_only = "edition \"2027\"\nconst STEP: u32 = 3\nfn add(v: u32) { v += STEP }\n";
    let t = Tree::new("doc-test-p");
    t.put(&[("sample.rc", doc_m), ("consumer.rc", cons)]);
    t.put(&[("library.rc", stale), ("prog.rc", SIMPLE)]);
    t.put(&[("bad/a.rc", SIMPLE), ("bad/recant.toml", "[unknown]\n")]);
    t.w("fail.rc", &SIMPLE.replace("[2]", "[99]"));
    let df = "|--format html|--json|--check|--test --zero-burn --json";
    parity(&t, "doc", "sample.rc", doc_m, df);
    let oc = "doc consumer.rc - --stdin-filepath=library.rc --json";
    let ov = t.run(oc, &stale.replace("= 1", "= 3"));
    assert!(ov.ok().contains("\"value\":\"3\"") && !ov.out.contains("\"value\":\"1\""));
    let ts = "|--engine both --opt|--json|--format sarif|--format junit|--list --json";
    parity(&t, "test", "prog.rc", SIMPLE, ts);
    parity(&t, "test", "sample.rc", doc_m, "--doc --json");
    let tb = t.in_("test -x --json bad/a.rc -", None);
    let tf = t.in_("test -x --json fail.rc -", Some(INVALID_UTF8));
    assert!(tb.out.contains("unknown table") && tf.out.contains("fail.rc"));
    let (lr, lp) = metered(&t, "test - --json", lib_only);
    assert!(lr.ok().contains("\"kind\":\"library\""));
    assert_eq!(lp, (lib_only.len() + "\nfn main() {}\n".len()) as u64);
}

#[test]
fn stdin_invalid_utf8_and_usage_errors_fail_before_reading() {
    let t = Tree::new("utf8-usage");
    t.put(&[("a.rc", CLEAN_2027), ("one.params", PARAMS_1MHZ)]);
    t.w("flat.vec", "// run: [0] -> [1]\n");
    t.w("ok.budgets", "- main data<=100\n");
    t.w("broken/recant.toml", "[package\n");
    let (bad, io, us) = (Some(INVALID_UTF8), "recant: stdin:", "recant: ");
    let subs = "analyze bench build check cost doc fuzz lint mir profile run test";
    for sub in subs.split_whitespace() {
        t.in_(&format!("{sub} -"), bad).says(Exit::Io, io);
        t.in_(&format!("{sub} - -"), None).says(Exit::Usage, us);
    }
    let extra = "bindgen - --lang c=recant: stdin:|debug - --commands status=recant: stdin:\
                 |diff a.rc -=recant: stdin:\
                 |diff a.rc - --stdin-filepath v.rc=recant: v.rc (stdin):\
                 |doc - --stdin-filepath v.rc=recant: v.rc (stdin):\
                 |harness - --vectors flat.vec --budgets ok.budgets=recant: stdin:\
                 |test - --stdin-filepath v.rc=recant: v.rc (stdin):";
    for pair in extra.split('|') {
        let (cmd, prefix) = pair.split_once('=').expect("pair");
        t.in_(cmd, bad).says(Exit::Io, prefix);
    }
    let conflicts = "diff - -|bindgen - - --lang c|debug -|debug - --script -|doc - --zero-burn\
                     |doc - --stdin-filepath broken|fuzz - --replay 0 --set x=1\
                     |harness - --budgets ok.budgets|lint --fix -|mir - --dot --json\
                     |profile - --params one.params|run - --round-trip --backward\
                     |test - --doc --prove|test - --list --format sarif\
                     |test - --params one.params";
    for cmd in conflicts.split('|') {
        t.in_(cmd, None).says(Exit::Usage, us);
    }
    let bm = "analyze -|bench -|cost -|doc -|fuzz -|profile -|debug - --commands status\
              |diff a.rc -|harness - --vectors flat.vec --budgets ok.budgets";
    for head in bm.split('|') {
        let r = t.in_(&format!("{head} --stdin-filepath broken/a.rc"), None);
        r.says(Exit::Diagnostics, us);
        assert!(r.err.contains("recant.toml"), "{head}");
    }
    let tm = t.in_("test - --stdin-filepath broken/a.rc --json", None);
    assert!(tm.code == Some(Exit::Diagnostics as i32) && tm.out.contains("recant.toml"));
}

#[test]
fn stdin_subcommands_appear_in_help_man_and_completions() {
    fn run(a: &[&str]) -> String {
        let r = recant(a);
        assert!(r.code == Exit::Ok && r.err.is_empty(), "{a:?}: {}", r.err);
        r.out
    }
    fn sec<'a>(t: &'a str, a: &str, b: &str) -> &'a str {
        t.split_once(a).expect(a).1.split_once(b).expect(b).0
    }
    let help = run(&["--help"]);
    let man = run(&["man", "recant"]).replace("\\-", "-");
    let [bash, zsh, fish] = ["bash", "zsh", "fish"].map(|s| run(&["completions", s]));
    let (flag, desc) = ("--stdin-filepath", "Name stdin (-)");
    let bi = ".BI --stdin-filepath \" PATH\"";
    let groups = "analyze cost profile=(input: FILE|-)\n\
                  bench bindgen build debug fuzz mir run=(input: FILE.rc|-)\n\
                  check doc test=(inputs: PATH|-...)\ndiff=(BASE or TARGET may be -)\n\
                  harness=(input: CANDIDATE.rc|-)\nlint=PATH|-...";
    for row in groups.lines() {
        let (cmds, marker) = row.split_once('=').expect("row");
        for cmd in cmds.split_whitespace() {
            let syn = sec(&help, &format!("\n  recant {cmd} "), "\n  recant ");
            assert!(syn.contains("--stdin-filepath PATH") && syn.contains(marker));
            let entry = sec(&man, &format!("\n.B {cmd}\n"), "\n.TP\n");
            assert!(entry.contains("standard input") && entry.contains(bi));
            let bb = sec(&bash, &format!("\n    {cmd})\n"), "\n      ;;\n");
            assert!(bb.contains(flag), "bash {cmd}");
            let zb = sec(&zsh, &format!("\n        {cmd})\n"), "\n          ;;\n");
            let zp = format!("'{flag}[");
            let has_z = |l: &str| l.trim_start().starts_with(&zp) && l.contains(desc);
            assert!(zb.lines().any(has_z), "zsh {cmd}");
            let fc = format!("-n '__fish_seen_subcommand_from {cmd}'");
            let has_f = |l: &&str| l.contains(&fc) && l.contains(" -l stdin-filepath ");
            assert!(fish.lines().find(has_f).expect(cmd).contains(desc));
        }
    }
}
