//! `recant laws` and the `recant check` gate (#973) on real programs: the
//! law table is spec/lang/laws.json byte for byte; a real mistake's JSON
//! diagnostic carries its fix hint and laws; `--budgets` passes a real
//! budget and refuses a tight one; `--prove` with no Z3 fails, and a program
//! with diagnostics is neither proved nor costed. With the solver, the
//! Stdlib v0 contracts are proved by live Z3 runs (a fresh certificate
//! cache) and a broken contract is refuted.

use crate::support::{Ran, Temp, example, examples_dir, no_tools, recant, recant_tools};
use recant_ast::diag::Code;
use recant_cli::exit::Exit;
use recant_smt::solver;
use recant_syntax::laws::LAWS;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scoped(name: &str) -> String {
    examples_dir()
        .join("scoped")
        .join(name)
        .display()
        .to_string()
}

#[test]
fn laws_json_is_spec_lang_laws_json() {
    let file = std::fs::read_to_string(root().join("spec/lang/laws.json")).expect("laws.json");
    let r = recant(&["laws", "--json"]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""));
    assert_eq!(r.out, file);
    let t = recant(&["laws"]);
    assert_eq!(t.code, Exit::Ok);
    for l in LAWS {
        let head = format!("{:<4} {:<9} {}", l.id, l.status.as_str(), l.name);
        assert!(t.out.lines().any(|x| x == head), "{head}\n{}", t.out);
    }
    assert_eq!(recant(&["laws", "--json", "--json"]).code, Exit::Usage);
    assert_eq!(recant(&["laws", "x.rc"]).code, Exit::Usage);
}

/// dot_product.rc with its first update made to read its own word.
fn self_update() -> Temp {
    let src = example("dot_product.rc").replacen("x6 += x0 * x3", "x6 += x0 * x6", 1);
    Temp::with("self_update.rc", &src)
}

#[test]
fn a_json_diagnostic_carries_its_hint_and_laws() {
    let t = self_update();
    let r = recant(&["check", &t.path().display().to_string(), "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("[\n{\"code\":\"R-WF-004\""), "{}", r.out);
    let hint = format!(
        "\"hint\":\"{}\",\"laws\":[\"L1\"]}}",
        Code::SelfUpdate.hint()
    );
    assert!(r.out.contains(&hint), "{}", r.out);
}

/// A gate with diagnostics: no proof is tried (so no Z3 is needed), no
/// budget is read, and the verdict fails.
#[test]
fn a_program_with_diagnostics_is_not_proved_or_costed() {
    let t = self_update();
    let f = t.path().display().to_string();
    let args = [
        "check",
        &f,
        "--prove",
        "--budgets",
        "missing.budgets",
        "--json",
    ];
    let r = recant_tools(&args, &no_tools());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    assert!(
        r.out.contains("\"diagnostics\":[{\"code\":\"R-WF-004\""),
        "{}",
        r.out
    );
    assert!(
        r.out.ends_with("\"proofs\":null,\"budgets\":null}\n"),
        "{}",
        r.out
    );
    assert!(
        r.out.contains(
            "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]"
        )
    );
}

#[test]
fn prove_without_z3_fails_and_names_why() {
    let f = scoped("q16_sat.rc");
    let r = recant_tools(&["check", &f, "--prove", "--json"], &no_tools());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    assert!(
        r.out
            .contains("\"proofs\":{\"solver\":null,\"error\":\"no Z3, so no contract is proved: "),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("\"contract_count\":3,\"results\":[]}"),
        "{}",
        r.out
    );
    assert!(r.err.contains("--prove: no Z3"), "{}", r.err);
    let h = recant_tools(&["check", &f, "--prove"], &no_tools());
    assert_eq!(h.code, Exit::Diagnostics);
    assert!(
        h.out
            .ends_with(": FAILED (laws checked: L1, L2, L3, L6, L7, L8, L10, L12)\n"),
        "{}",
        h.out
    );
}

fn budget_file(tag: &str, limit: &str) -> Temp {
    let line = format!("spec/lang/examples/dot_product.rc main {limit}\n");
    Temp::with(tag, &line)
}

#[test]
fn budgets_pass_a_real_budget_and_refuse_a_tight_one() {
    let f = examples_dir().join("dot_product.rc").display().to_string();
    let worst = "\"worst\":{\"data\":7,\"erased_bits\":0,\"fanouts\":13,\"parks\":0,\"memory\":0,\"control\":5,\"io\":0}";
    let ok = budget_file("ok.budgets", "data<=12 erased_bits<=0");
    let b = ok.path().display().to_string();
    let r = recant(&["check", &f, "--budgets", &b, "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":true,"), "{}", r.out);
    assert!(r.out.contains(
        "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L4\",\"L5\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]"
    ));
    assert!(
        r.out
            .contains("\"program\":\"spec/lang/examples/dot_product.rc\",\"label\":\"CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward")
    );
    let entry =
        format!("{{\"procedure\":\"main\",\"limits\":{{\"data\":12,\"erased_bits\":0}},{worst},");
    assert!(r.out.contains(&entry), "{}", r.out);
    assert!(
        r.out.ends_with(",\"ok\":true}],\"refusals\":[]}}\n"),
        "{}",
        r.out
    );
    let tight = budget_file("tight.budgets", "data<=2");
    let b = tight.path().display().to_string();
    let r = recant(&["check", &f, "--budgets", &b, "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    assert!(
        r.out
            .contains(",\"ok\":false}],\"refusals\":[{\"code\":\"R-NRG-003\""),
        "{}",
        r.out
    );
    let h = recant(&["check", &f, "--budgets", &b]);
    assert_eq!(h.code, Exit::Diagnostics);
    assert!(
        h.out.contains("  main  over its budget: data=7 "),
        "{}",
        h.out
    );
    assert_eq!(
        recant(&["check", &f, "--params", "x.params"]).code,
        Exit::Usage
    );
}

#[test]
fn multiple_budget_rows_for_one_procedure_report_independent_ok_verdicts() {
    let f = examples_dir().join("memory/burn.rc").display().to_string();
    let two = Temp::with(
        "two_rows.budgets",
        "spec/lang/examples/memory/burn.rc main data<=0\nspec/lang/examples/memory/burn.rc main erased_bits<=32\n",
    );
    let b = two.path().display().to_string();
    let r = recant(&["check", &f, "--budgets", &b, "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let entries = r.out.split("\"entries\":[").nth(1).expect("entries");
    assert!(
        entries.contains("\"limits\":{\"data\":0},")
            && entries
                .contains("\"ok\":false},{\"procedure\":\"main\",\"limits\":{\"erased_bits\":32},"),
        "{}",
        r.out
    );
    assert!(
        entries.contains(",\"ok\":true}],\"refusals\":["),
        "{}",
        r.out
    );
}

#[test]
fn check_prove_fails_on_malformed_run_line() {
    let src = format!(
        "{}\n// run: bad\n",
        std::fs::read_to_string(scoped("q16_sat.rc")).unwrap()
    );
    let t = Temp::with("q16_bad_run.rc", &src);
    let f = t.path().display().to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &no_tools());
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.out.is_empty(), "{}", r.out);
    assert!(r.err.contains("START -> RESULT"), "{}", r.err);
}

/// A tools directory whose only entry is the pinned Z3 of the real one:
/// its certificate cache starts empty, so every answer is a live run.
pub(crate) fn fresh_tools(t: &Temp) -> PathBuf {
    let z3 = format!("z3-{}", solver::version());
    std::fs::create_dir_all(t.path()).expect("a tools directory");
    let real = solver::tools_dir().join(&z3);
    assert!(
        real.join("bin/z3").is_file(),
        "no Z3 at {real:?}: scripts/smt/setup.sh"
    );
    std::os::unix::fs::symlink(&real, t.path().join(&z3)).expect("a link to the pinned Z3");
    t.path().to_path_buf()
}

/// `file`'s contracts, of `procs`, are all proved: the JSON verdict.
pub(crate) fn proved(tools: &Path, file: &str, procs: &[&str]) -> String {
    let r = recant_tools(&["check", file, "--prove", "--json"], tools);
    assert_eq!(r.code, Exit::Ok, "{file}: {r:?}");
    assert!(r.out.starts_with("{\"ok\":true,"), "{}", r.out);
    let solver = format!("\"solver\":\"z3 {}\",\"error\":null", solver::version());
    assert!(r.out.contains(&solver), "{}", r.out);
    let count = format!("\"contract_count\":{},", procs.len());
    assert!(r.out.contains(&count), "{}", r.out);
    for p in procs {
        let one = format!("{{\"procedure\":\"{p}\",\"outcome\":\"proved\",\"detail\":null,");
        assert!(r.out.contains(&one), "{file}: {p}: {}", r.out);
    }
    println!("check --prove: {file}: {} proved", procs.len());
    r.out
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on the Stdlib v0 contracts and a broken one, live"]
fn with_the_solver_check_prove_proves_the_stdlib_and_refutes_a_broken_contract() {
    let tools = solver::tools_dir();
    let modern = Temp::with("ed2027-proof.rc", crate::ed2027::MIX);
    proved(&tools, modern.path().to_str().unwrap(), &["add"]);
    proved(
        &tools,
        &scoped("q16_sat.rc"),
        &["q16_add", "q16_sub", "q16_mul"],
    );
    proved(&tools, &scoped("bitonic8.rc"), &["bitonic8"]);
    let fir = proved(&tools, &scoped("fir_array.rc"), &["main"]);
    assert!(
        fir.contains("\"fuel\":[4,3],\"memory\":8,\"clauses\":12}"),
        "{fir}"
    );
    proved(&tools, &scoped("iir_biquad_q14.rc"), &["biquad_q14"]);
    let mix = proved(&tools, &scoped("array_mix_proc.rc"), &["mix"]);
    assert!(
        mix.contains("\"fuel\":[3,3],\"memory\":16,\"clauses\":9}"),
        "{mix}"
    );
    let src = std::fs::read_to_string(scoped("q16_sat.rc")).expect("q16_sat.rc");
    let from = "    r.val += I32_MAX + (a >> SIGN)\n  else\n    r.val += a + b";
    assert!(src.contains(from), "the edit applies");
    let to = "    r.val += I32_MAX + (a >> SIGN) + 1\n  else\n    r.val += a + b";
    let broken = Temp::with("q16_broken.rc", &src.replacen(from, to, 1));
    let f = broken.path().display().to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let refuted =
        "{\"procedure\":\"q16_add\",\"outcome\":\"refuted\",\"detail\":\"counterexample: ";
    assert!(r.out.contains(refuted), "{}", r.out);
    for p in ["q16_sub", "q16_mul"] {
        let one = format!("{{\"procedure\":\"{p}\",\"outcome\":\"proved\",");
        assert!(r.out.contains(&one), "{p}: {}", r.out);
    }
}

#[cfg(unix)]
fn mkfifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("mkfifo runs");
    assert!(status.success(), "mkfifo failed for {}", path.display());
}

#[cfg(unix)]
fn write_fifo_bounded(
    fifo: &Path,
    data: &[u8],
    child: &mut std::process::Child,
) -> Result<(), String> {
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::Duration;

    let path = fifo.to_path_buf();
    let payload = data.to_vec();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(recant_meter::carry(move || {
        let res = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
            file.write_all(&payload)?;
            Ok(())
        })();
        let _ = tx.send(res.map_err(|e| e.to_string()));
    }));
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(res) => {
            let _ = handle.join();
            res
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _drain = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(fifo);
            let _ = handle.join();
            Err(format!("timed out feeding FIFO {}", fifo.display()))
        }
    }
}

#[cfg(unix)]
fn wait_output_bounded(child: std::process::Child) -> Result<std::process::Output, String> {
    crate::support::wait_bounded(child, std::time::Duration::from_secs(5))
}

#[test]
fn check_batch_cache_isolates_untraversable_keys_and_guards_permissions() {
    use crate::support::recant_in;

    let helper = "edition \"2027\"\nconst STEP: u32 = 2\n";
    let valid_src = "edition \"2027\"\nimport \"../vendor/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n";
    let missing_src = "edition \"2027\"\nimport \"./missing/../../vendor/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n";
    let regular_src = "edition \"2027\"\nimport \"./regular.txt/../../vendor/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n";
    let dot_src = "edition \"2027\"\nimport \"../vendor/helper.rc/.\" as H\nx: u32\nfn main() { x += H::STEP }\n";
    let dir = crate::lint_uncompute::TempDir::new("check-batch-keys");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).expect("src");
    std::fs::create_dir_all(root.join("vendor")).expect("vendor");
    std::fs::write(root.join("vendor/helper.rc"), helper).expect("helper");
    std::fs::write(root.join("src/regular.txt"), "not a dir\n").expect("regular");
    std::fs::write(root.join("src/a_missing.rc"), missing_src).expect("a_missing");
    std::fs::write(root.join("src/a_regular.rc"), regular_src).expect("a_regular");
    std::fs::write(root.join("src/a_dot.rc"), dot_src).expect("a_dot");
    std::fs::write(root.join("src/a_valid.rc"), valid_src).expect("a_valid");
    std::fs::write(root.join("src/z_missing.rc"), missing_src).expect("z_missing");
    std::fs::write(root.join("src/z_regular.rc"), regular_src).expect("z_regular");
    std::fs::write(root.join("src/z_dot.rc"), dot_src).expect("z_dot");
    std::fs::write(root.join("src/z_valid.rc"), valid_src).expect("z_valid");

    for bad in ["src/a_missing.rc", "src/a_regular.rc", "src/a_dot.rc"] {
        let inv_first = recant_in(root, &["check", "--json", bad, "src/z_valid.rc"]);
        assert_eq!(inv_first.code, Exit::Diagnostics, "{bad}: {inv_first:?}");
        assert!(
            inv_first
                .out
                .contains("\"files_passed\":1,\"files_failed\":1")
                && inv_first
                    .out
                    .contains("\"file\":\"src/z_valid.rc\",\"ok\":true")
                && inv_first
                    .out
                    .contains(&format!("\"file\":\"{bad}\",\"ok\":false"))
                && inv_first.out.contains("R-WF-025"),
            "{bad}: {inv_first:?}"
        );
    }

    for bad in ["src/z_missing.rc", "src/z_regular.rc", "src/z_dot.rc"] {
        let valid_first = recant_in(root, &["check", "--json", "src/a_valid.rc", bad]);
        assert_eq!(
            valid_first.code,
            Exit::Diagnostics,
            "{bad}: {valid_first:?}"
        );
        assert!(
            valid_first
                .out
                .contains("\"files_passed\":1,\"files_failed\":1")
                && valid_first
                    .out
                    .contains("\"file\":\"src/a_valid.rc\",\"ok\":true")
                && valid_first
                    .out
                    .contains(&format!("\"file\":\"{bad}\",\"ok\":false"))
                && valid_first.out.contains("R-WF-025"),
            "{bad}: {valid_first:?}"
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }

        let locked_src = "edition \"2027\"\nimport \"../locked/../vendor/helper.rc\" as H\nx: u32\nfn main() { x += H::STEP }\n";
        let perm_dir = crate::lint_uncompute::TempDir::new("check-perm-guard");
        let proot = perm_dir.path();
        std::fs::create_dir_all(proot.join("src")).expect("src");
        std::fs::create_dir_all(proot.join("vendor")).expect("vendor");
        std::fs::create_dir_all(proot.join("locked")).expect("locked");
        std::fs::write(proot.join("vendor/helper.rc"), helper).expect("helper");
        std::fs::write(proot.join("src/a_locked.rc"), locked_src).expect("a_locked");
        std::fs::write(proot.join("src/a_valid.rc"), valid_src).expect("a_valid");
        std::fs::write(proot.join("src/z_locked.rc"), locked_src).expect("z_locked");
        std::fs::write(proot.join("src/z_valid.rc"), valid_src).expect("z_valid");
        let locked = proot.join("locked");
        let _restore = RestoreMode(locked.clone());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");

        if std::fs::read_to_string(proot.join("locked/../vendor/helper.rc")).is_err() {
            let direct = recant_in(proot, &["check", "./locked/../src/a_valid.rc"]);
            assert_eq!(direct.code, Exit::Io, "direct chmod 000 bypass: {direct:?}");

            let locked_first = recant_in(
                proot,
                &["check", "--json", "src/a_locked.rc", "src/z_valid.rc"],
            );
            assert_eq!(locked_first.code, Exit::Diagnostics, "{locked_first:?}");
            assert!(
                locked_first
                    .out
                    .contains("\"files_passed\":1,\"files_failed\":1")
                    && locked_first
                        .out
                        .contains("\"file\":\"src/z_valid.rc\",\"ok\":true")
                    && locked_first.out.contains("R-WF-025"),
                "{locked_first:?}"
            );

            let valid_first = recant_in(
                proot,
                &["check", "--json", "src/a_valid.rc", "src/z_locked.rc"],
            );
            assert_eq!(valid_first.code, Exit::Diagnostics, "{valid_first:?}");
            assert!(
                valid_first
                    .out
                    .contains("\"files_passed\":1,\"files_failed\":1")
                    && valid_first
                        .out
                        .contains("\"file\":\"src/z_locked.rc\",\"ok\":false")
                    && valid_first.out.contains("R-WF-025"),
                "{valid_first:?}"
            );
        }

        let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n";
        let vendor_manifest =
            "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n";
        let leaf = "edition \"2027\"\nconst fn step() -> u32 { 1 }\n";
        let lib = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nconst STEP: u32 = leaf::step()\n";
        let prog = "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nx: u32\nfn main() { x += pkg::STEP }\n";

        let fifo_dir = crate::lint_uncompute::TempDir::new("check-batch-fifo-shared");
        let froot = fifo_dir.path();
        std::fs::create_dir_all(froot.join("vendor")).expect("vendor");
        std::fs::write(froot.join("a.rc"), prog).expect("a.rc");
        std::fs::write(froot.join("b.rc"), prog).expect("b.rc");
        let root_m = froot.join("recant.toml");
        let vendor_m = froot.join("vendor/recant.toml");
        let lib_fifo = froot.join("vendor/lib.rc");
        let leaf_fifo = froot.join("vendor/leaf.rc");
        mkfifo(&root_m);
        mkfifo(&vendor_m);
        mkfifo(&lib_fifo);
        mkfifo(&leaf_fifo);

        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["check", "--json", "a.rc", "b.rc"])
            .current_dir(froot)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check batch");

        write_fifo_bounded(&root_m, manifest.as_bytes(), &mut child).expect("feed root manifest");
        std::fs::remove_file(&root_m).expect("rm root manifest fifo");
        std::fs::write(&root_m, "[broken\n").expect("replace root manifest");

        write_fifo_bounded(&lib_fifo, lib.as_bytes(), &mut child).expect("feed lib fifo");
        std::fs::remove_file(&lib_fifo).expect("rm lib fifo");
        std::fs::write(&lib_fifo, "broken syntax").expect("replace lib");

        write_fifo_bounded(&vendor_m, vendor_manifest.as_bytes(), &mut child)
            .expect("feed vendor manifest");
        std::fs::remove_file(&vendor_m).expect("rm vendor manifest fifo");
        std::fs::write(&vendor_m, "[broken\n").expect("replace vendor manifest");

        write_fifo_bounded(&leaf_fifo, leaf.as_bytes(), &mut child).expect("feed leaf fifo");

        let out = wait_output_bounded(child).expect("wait recant check batch");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(Exit::Ok as i32),
            "batch fifo: stdout={stdout}\nstderr={stderr}"
        );
        assert!(
            stdout.contains("\"files_checked\":2,\"files_passed\":2,\"files_failed\":0"),
            "batch fifo: stdout={stdout}"
        );

        let lib_bad_dir = crate::lint_uncompute::TempDir::new("check-library-bad-vendor-fifo");
        let lroot = lib_bad_dir.path();
        std::fs::create_dir_all(lroot.join("vendor")).expect("vendor");
        std::fs::write(lroot.join("recant.toml"), manifest).expect("manifest");
        std::fs::write(lroot.join("vendor/lib.rc"), lib).expect("lib");
        std::fs::write(lroot.join("vendor/leaf.rc"), leaf).expect("leaf");
        std::fs::write(
            lroot.join("lib_only.rc"),
            "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nfn helper(x: &mut u32) { x += pkg::STEP }\n",
        )
        .expect("lib_only");
        let bad_vendor_m = lroot.join("vendor/recant.toml");
        mkfifo(&bad_vendor_m);

        let mut lib_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["check", "--library", "--json", "lib_only.rc"])
            .current_dir(lroot)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check --library bad vendor");
        write_fifo_bounded(&bad_vendor_m, b"[broken\n", &mut lib_child)
            .expect("feed bad vendor manifest once on --library retry");
        let lib_out = wait_output_bounded(lib_child).expect("wait recant check --library");
        let lib_stdout = String::from_utf8_lossy(&lib_out.stdout);
        assert_eq!(
            lib_out.status.code(),
            Some(Exit::Diagnostics as i32),
            "library bad vendor: stdout={lib_stdout}"
        );
        assert!(lib_stdout.contains("R-WF-025"), "{lib_stdout}");

        for batch in [false, true] {
            let tag = if batch {
                "check-library-rename-batch"
            } else {
                "check-library-rename-single"
            };
            let lib_rename_dir = crate::lint_uncompute::TempDir::new(tag);
            let lrroot = lib_rename_dir.path();
            std::fs::write(
                lrroot.join("lib_only.rc"),
                "edition \"2027\"\nimport \"dep.rc\" as dep\nimport \"gate.rc\" as gate\nfn helper(x: &mut u32) { x += dep::STEP + gate::OK }\n",
            )
            .expect("lib_only.rc");
            std::fs::write(
                lrroot.join("ok.rc"),
                "edition \"2027\"\nx: u32\nfn main() { x += 1 }\n",
            )
            .expect("ok.rc");
            let lr_dep = lrroot.join("dep.rc");
            let lr_gate = lrroot.join("gate.rc");
            mkfifo(&lr_dep);
            mkfifo(&lr_gate);
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
            cmd.args(["check", "--library", "--json", "lib_only.rc"]);
            if batch {
                cmd.arg("ok.rc");
            }
            let mut lr_child = cmd
                .current_dir(lrroot)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn recant check --library rename import");
            write_fifo_bounded(
                &lr_dep,
                b"edition \"2027\"\nconst STEP: u32 = 2\n",
                &mut lr_child,
            )
            .expect("feed dep.rc FIFO in pass 1");
            std::fs::rename(&lr_dep, lrroot.join("dep_moved.rc"))
                .expect("rename dep.rc before stub retry");
            write_fifo_bounded(
                &lr_gate,
                b"edition \"2027\"\nconst OK: u32 = 1\n",
                &mut lr_child,
            )
            .expect("release gate.rc after rename");
            let lr_out = wait_output_bounded(lr_child).expect("wait recant check --library rename");
            let lr_stdout = String::from_utf8_lossy(&lr_out.stdout);
            let lr_stderr = String::from_utf8_lossy(&lr_out.stderr);
            assert_eq!(
                lr_out.status.code(),
                Some(Exit::Ok as i32),
                "library rename import (batch={batch}) failed: stdout={lr_stdout}\nstderr={lr_stderr}"
            );
        }

        let lib_retarget_bad =
            crate::lint_uncompute::TempDir::new("check-library-retarget-invalid-next");
        let lbr = lib_retarget_bad.path();
        std::fs::write(
            lbr.join("a_lib.rc"),
            "edition \"2027\"\nimport \"link.rc\" as dep\nimport \"gate.rc\" as gate\nfn helper(x: &mut u32) { x += dep::STEP + gate::OK }\n",
        )
        .expect("a_lib.rc");
        std::fs::write(
            lbr.join("z_bad.rc"),
            "edition \"2027\"\nx: u32\nfn main() { x += }\n",
        )
        .expect("z_bad.rc");
        let lb_good = lbr.join("good.rc");
        let lb_gate = lbr.join("gate.rc");
        mkfifo(&lb_good);
        mkfifo(&lb_gate);
        let lb_link = lbr.join("link.rc");
        std::os::unix::fs::symlink(&lb_good, &lb_link).expect("symlink link -> good");
        let mut lb_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["check", "--library", "--json", "a_lib.rc", "z_bad.rc"])
            .current_dir(lbr)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check --library retarget bad");
        write_fifo_bounded(
            &lb_good,
            b"edition \"2027\"\nconst STEP: u32 = 2\n",
            &mut lb_child,
        )
        .expect("feed good.rc FIFO");
        std::fs::remove_file(&lb_link).expect("rm link");
        std::os::unix::fs::symlink(lbr.join("z_bad.rc"), &lb_link).expect("retarget to z_bad.rc");
        write_fifo_bounded(
            &lb_gate,
            b"edition \"2027\"\nconst OK: u32 = 1\n",
            &mut lb_child,
        )
        .expect("release gate");
        let lb_out = wait_output_bounded(lb_child).expect("wait recant check retarget bad");
        let lb_stdout = String::from_utf8_lossy(&lb_out.stdout);
        assert_eq!(
            lb_out.status.code(),
            Some(Exit::Diagnostics as i32),
            "library retry poisoned z_bad.rc: stdout={lb_stdout}"
        );
        assert!(
            lb_stdout.contains("\"file\":\"a_lib.rc\",\"ok\":true")
                && lb_stdout.contains("\"file\":\"z_bad.rc\",\"ok\":false"),
            "library retry poisoned z_bad.rc: stdout={lb_stdout}"
        );

        let lib_retarget_new =
            crate::lint_uncompute::TempDir::new("check-library-retarget-new-export");
        let lnr = lib_retarget_new.path();
        std::fs::write(
            lnr.join("a_lib.rc"),
            "edition \"2027\"\nimport \"link.rc\" as dep\nimport \"gate.rc\" as gate\nfn helper(x: &mut u32) { x += dep::STEP + gate::OK }\n",
        )
        .expect("a_lib.rc");
        std::fs::write(
            lnr.join("new_dep.rc"),
            "edition \"2027\"\nconst NEW_VAL: u32 = 9\n",
        )
        .expect("new_dep.rc");
        std::fs::write(
            lnr.join("z_user.rc"),
            "edition \"2027\"\nimport \"new_dep.rc\" as nd\nx: u32\nfn main() { x += nd::NEW_VAL }\n",
        )
        .expect("z_user.rc");
        let ln_good = lnr.join("good.rc");
        let ln_gate = lnr.join("gate.rc");
        mkfifo(&ln_good);
        mkfifo(&ln_gate);
        let ln_link = lnr.join("link.rc");
        std::os::unix::fs::symlink(&ln_good, &ln_link).expect("symlink link -> good");
        let mut ln_child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["check", "--library", "--json", "a_lib.rc", "z_user.rc"])
            .current_dir(lnr)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check --library retarget new export");
        write_fifo_bounded(
            &ln_good,
            b"edition \"2027\"\nconst STEP: u32 = 2\n",
            &mut ln_child,
        )
        .expect("feed good.rc FIFO");
        std::fs::remove_file(&ln_link).expect("rm link");
        std::os::unix::fs::symlink(lnr.join("new_dep.rc"), &ln_link)
            .expect("retarget to new_dep.rc");
        write_fifo_bounded(
            &ln_gate,
            b"edition \"2027\"\nconst OK: u32 = 1\n",
            &mut ln_child,
        )
        .expect("release gate");
        let ln_out = wait_output_bounded(ln_child).expect("wait recant check retarget new");
        let ln_stdout = String::from_utf8_lossy(&ln_out.stdout);
        assert_eq!(
            ln_out.status.code(),
            Some(Exit::Ok as i32),
            "library retry poisoned new_dep.rc: stdout={ln_stdout}"
        );
        assert!(
            ln_stdout.contains("\"files_checked\":2,\"files_passed\":2,\"files_failed\":0"),
            "library retry poisoned new_dep.rc: stdout={ln_stdout}"
        );

        let retarget_dir = crate::lint_uncompute::TempDir::new("check-batch-retarget-symlink");
        let rroot = retarget_dir.path();
        std::fs::create_dir_all(rroot.join("src")).expect("src");
        std::fs::create_dir_all(rroot.join("vendor")).expect("vendor");
        std::fs::write(
            rroot.join("src/a.rc"),
            "edition \"2027\"\nimport \"link.rc\" as dep\nx: u32\nfn main() { x += dep::STEP }\n",
        )
        .expect("a.rc");
        std::fs::write(
            rroot.join("src/b.rc"),
            "edition \"2027\"\nx: u32\nfn main() { x += missing_var }\n",
        )
        .expect("b.rc");
        let rlib_fifo = rroot.join("vendor/lib.rc");
        let rleaf_fifo = rroot.join("vendor/leaf.rc");
        mkfifo(&rlib_fifo);
        mkfifo(&rleaf_fifo);
        let rlink = rroot.join("src/link.rc");
        std::os::unix::fs::symlink(&rlib_fifo, &rlink).expect("create symlink");

        let mut rchild = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["check", "--json", "src/a.rc", "src/b.rc"])
            .current_dir(rroot)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check retarget");
        let rlib = "edition \"2027\"\nimport \"../vendor/leaf.rc\" as leaf\nconst STEP: u32 = leaf::step()\n";
        write_fifo_bounded(&rlib_fifo, rlib.as_bytes(), &mut rchild).expect("feed lib fifo");
        std::fs::remove_file(&rlink).expect("rm link");
        std::os::unix::fs::symlink(rroot.join("src/b.rc"), &rlink).expect("retarget link");
        write_fifo_bounded(&rleaf_fifo, leaf.as_bytes(), &mut rchild).expect("feed leaf fifo");
        let rout = wait_output_bounded(rchild).expect("wait recant check retarget");
        let rstdout = String::from_utf8_lossy(&rout.stdout);
        assert_eq!(
            rout.status.code(),
            Some(Exit::Diagnostics as i32),
            "retarget: stdout={rstdout}"
        );
        assert!(
            rstdout.contains("\"file\":\"src/a.rc\",\"ok\":true")
                && rstdout.contains("\"file\":\"src/b.rc\",\"ok\":false"),
            "retarget poisoned src/b.rc: {rstdout}"
        );

        let swap_dir = crate::lint_uncompute::TempDir::new("check-batch-abs-symlink-swap");
        let sroot = swap_dir.path();
        std::fs::write(
            sroot.join("a.rc"),
            "edition \"2027\"\nimport \"shared.rc\" as shared\nx: u32\nfn main() { x += shared::OLD }\n",
        )
        .expect("a.rc");
        std::fs::write(
            sroot.join("b.rc"),
            "edition \"2027\"\nimport \"shared.rc\" as shared\nx: u32\nfn main() { x += shared::NEW }\n",
        )
        .expect("b.rc");
        std::fs::write(
            sroot.join("shared.rc"),
            "edition \"2027\"\nimport \"gate1.rc\" as g1\nimport \"gate2.rc\" as g2\nconst OLD: u32 = g1::A + g2::B\n",
        )
        .expect("shared.rc");
        std::fs::write(
            sroot.join("new.rc"),
            "edition \"2027\"\nconst NEW: u32 = 7\n",
        )
        .expect("new.rc");
        let gate1 = sroot.join("gate1.rc");
        let gate2 = sroot.join("gate2.rc");
        mkfifo(&gate1);
        mkfifo(&gate2);
        let abs_a = sroot.join("a.rc");
        let abs_b = sroot.join("b.rc");
        let abs_shared = sroot.join("shared.rc");
        let abs_new = sroot.join("new.rc");
        let mut schild = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args([
                "check",
                "--json",
                abs_a.to_str().expect("utf8 a"),
                abs_b.to_str().expect("utf8 b"),
            ])
            .current_dir(sroot)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check swap");
        write_fifo_bounded(&gate1, b"edition \"2027\"\nconst A: u32 = 1\n", &mut schild)
            .expect("feed gate1");
        std::fs::remove_file(&abs_shared).expect("rm shared");
        std::os::unix::fs::symlink(&abs_new, &abs_shared).expect("swap shared");
        write_fifo_bounded(&gate2, b"edition \"2027\"\nconst B: u32 = 2\n", &mut schild)
            .expect("feed gate2");
        let sout = wait_output_bounded(schild).expect("wait recant check swap");
        let sstdout = String::from_utf8_lossy(&sout.stdout);
        let sstderr = String::from_utf8_lossy(&sout.stderr);
        assert_eq!(
            sout.status.code(),
            Some(Exit::Ok as i32),
            "swap: stdout={sstdout}\nstderr={sstderr}"
        );
        assert!(
            sstdout.contains("\"files_checked\":2,\"files_passed\":2,\"files_failed\":0"),
            "swap: stdout={sstdout}"
        );

        let vanished_dir = crate::lint_uncompute::TempDir::new("check-batch-utf8-vanished");
        let vroot = vanished_dir.path();
        std::fs::create_dir_all(vroot.join("vendor")).expect("vendor");
        std::fs::write(
            vroot.join("a.rc"),
            "edition \"2027\"\nimport \"./vendor/lib.rc\" as dep\nimport \"./vendor/gate.rc\" as gate\nx: u32\nfn main() { x += dep::STEP + gate::OK }\n",
        )
        .expect("a.rc");
        std::fs::write(
            vroot.join("b.rc"),
            "edition \"2027\"\nimport \"./vendor/lib.rc\" as dep\nx: u32\nfn main() { x += dep::STEP }\n",
        )
        .expect("b.rc");
        let vlib = vroot.join("vendor/lib.rc");
        let vgate = vroot.join("vendor/gate.rc");
        mkfifo(&vlib);
        mkfifo(&vgate);
        let mut vchild = Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(["check", "--json", "a.rc", "b.rc"])
            .current_dir(vroot)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant check vanished utf8");
        write_fifo_bounded(&vlib, &[0xff, 0xfe, b'\n'], &mut vchild)
            .expect("feed invalid UTF-8 FIFO once");
        std::fs::remove_file(&vlib).expect("remove vanished FIFO before record_snapshot");
        write_fifo_bounded(
            &vgate,
            b"edition \"2027\"\nconst OK: u32 = 1\n",
            &mut vchild,
        )
        .expect("release gate FIFO after removal");
        let vout = wait_output_bounded(vchild).expect("wait recant check vanished");
        let vstdout = String::from_utf8_lossy(&vout.stdout);
        assert_eq!(
            vout.status.code(),
            Some(Exit::Diagnostics as i32),
            "vanished: stdout={vstdout}"
        );
        let split_at = vstdout.find("\"file\":\"b.rc\"").expect("b.rc json entry");
        let (a_part, b_part) = vstdout.split_at(split_at);
        assert!(
            a_part.contains("UTF-8"),
            "a.rc should report UTF-8: {vstdout}"
        );
        assert!(
            !b_part.contains("UTF-8") && b_part.contains("cannot read imported file"),
            "b.rc reused UTF-8 error for vanished file: {vstdout}"
        );
    }
}

fn collect_fast_apps(path: &Path, explicit: bool, out: &mut Vec<String>) {
    let kind = std::fs::symlink_metadata(path)
        .unwrap_or_else(|e| panic!("{path:?}: {e}"))
        .file_type();
    if kind.is_symlink() {
        return;
    }
    if kind.is_dir() {
        if explicit
            || !path
                .file_name()
                .is_some_and(|n| n == "target" || n.as_encoded_bytes().starts_with(b"."))
        {
            let mut entries = std::fs::read_dir(path)
                .unwrap_or_else(|e| panic!("{path:?}: {e}"))
                .collect::<Result<Vec<_>, _>>()
                .unwrap_or_else(|e| panic!("{path:?}: {e}"));
            entries.sort_by_key(std::fs::DirEntry::file_name);
            for entry in entries {
                collect_fast_apps(&entry.path(), false, out);
            }
        }
        return;
    }
    if kind.is_file() && path.extension().is_some_and(|x| x == "rc") {
        let heavy = path
            .file_name()
            .is_some_and(|n| n == "auv_nav_tick.rc" || n == "vibration_monitor.rc");
        if !heavy {
            out.push(path.display().to_string());
        }
    }
}

fn static_law_gate(paths: &[&str]) -> Ran {
    let mut args = vec!["check", "--library", "--json"];
    args.extend_from_slice(paths);
    recant(&args)
}

#[test]
fn representative_stdlib_and_fast_apps_pass_the_static_law_gate() {
    let bits = scoped("bits.rc");
    let mut paths = vec![bits.clone(), scoped("signed.rc")];
    let apps_dir = root().join("spec/apps");
    let mut apps = Vec::new();
    collect_fast_apps(&apps_dir, true, &mut apps);
    assert!(!apps.is_empty());
    assert!(apps.iter().any(|p| p.ends_with("authenticator.rc")));
    paths.extend(apps);
    let total = paths.len();
    let args: Vec<&str> = paths.iter().map(String::as_str).collect();
    let r = static_law_gate(&args);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{}", r.err);
    let head = format!(
        "{{\"ok\":true,\"files_checked\":{total},\"files_passed\":{total},\"files_failed\":0,\"stopped_early\":false,\"files\":["
    );
    assert!(r.out.starts_with(&head), "{}", r.out);
    let entries: Vec<&str> = r.out.split("{\"file\":\"").skip(1).collect();
    assert_eq!(entries.len(), total, "{}", r.out);
    let bits_json = recant_syntax::render::string(&bits);
    let bits_prefix = bits_json.strip_prefix('"').expect("quoted path");
    let required = ["\"L1\"", "\"L2\"", "\"L6\"", "\"L7\"", "\"L8\"", "\"L12\""];
    let mut saw_library = false;
    for entry in entries {
        let is_bits = entry.starts_with(bits_prefix);
        if is_bits {
            saw_library = true;
        }
        let status = format!("\",\"ok\":true,\"library\":{is_bits},");
        assert!(entry.contains(&status), "{entry}");
        assert!(entry.contains(",\"diagnostics\":[],"), "{entry}");
        let laws = entry
            .split("\"laws_checked\":[")
            .nth(1)
            .and_then(|rest| rest.split(']').next())
            .unwrap_or_else(|| panic!("no laws_checked: {entry}"));
        for law in required {
            assert!(laws.contains(law), "missing {law}: {entry}");
        }
    }
    assert!(saw_library, "{}", r.out);

    let src = std::fs::read_to_string(&bits).expect("bits.rc");
    let target = "    x ^= t >> 1\n";
    assert!(src.contains(target));
    let bad_dir = crate::lint_uncompute::TempDir::new("law-gate-self-update");
    let mutated = src.replacen(target, "    x += x\n", 1);
    let bad_file = bad_dir.path().join("bits.rc");
    std::fs::write(&bad_file, mutated).expect("write bits.rc");
    let bad_path = bad_dir.path().display().to_string();
    let bad = static_law_gate(&[&bad_path]);
    assert_eq!(bad.code, Exit::Diagnostics, "{bad:?}");
    assert!(bad.err.is_empty(), "{}", bad.err);
    let bad_head = "{\"ok\":false,\"files_checked\":1,\"files_passed\":0,\"files_failed\":1,";
    let out = bad.out.as_str();
    assert!(out.starts_with(bad_head), "{out}");
    assert!(out.contains("\",\"ok\":false,\"library\":true,"), "{out}");
    assert!(out.contains("\"code\":\"R-WF-004\""), "{out}");
    assert!(out.contains("\"laws\":[\"L1\"]"), "{out}");
}
