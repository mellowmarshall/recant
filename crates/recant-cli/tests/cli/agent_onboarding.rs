#![doc = "End-to-end verification of SKILL.md, llms.txt zero-drift sync, `recant init --agent`, and `recant doctor --agent`."]

use crate::script_flag::parse_json;
use crate::support::root;
use crate::support::{Temp, TempDir, recant, recant_in};
use recant_ast::diag::CODES;
use recant_cli::agent_docs::{check_sync, collect_stdlib, render_llms_txt, render_skill_md};
use recant_cli::args_flags::{COMMANDS, flag_values};
use recant_cli::exit::Exit;
use recant_syntax::laws::LAWS;
use std::fs;
use std::path::Path;
use std::process::Command;

fn ok_out(r: crate::support::Ran) -> String {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

#[test]
#[ignore = "audit: periodic CLI completions/man/onboarding parity"]
fn generated_references_distinguish_workspace_apis_from_cli_commands() {
    let repo = root();
    for reference in [
        render_skill_md(&repo).unwrap(),
        render_llms_txt(&repo).unwrap(),
    ] {
        let (language, rest) = reference
            .split_once("### Rust workspace libraries and examples\n")
            .unwrap();
        assert!(language.contains("The self-hosted compiler lowers these constructs to C."));
        let (workspace, rest) = rest.split_once("### Recant CLI\n").unwrap();
        for (name, terms) in [
            ("recant-engine", &["GALS", "2LAL", "photonic", "WDM"][..]),
            ("recant-sim", &["closed-ring RTWO", "3D electro-thermal"]),
            (
                "recant-energy",
                &["PVT", "yield", "Sobol", "[I] UNCALIBRATED"],
            ),
            (
                "recant-layout",
                &["islands", "WDM", "check_co_drc", "FullDie::spice"],
            ),
            ("recant-netlist", &["phase-balanced", "Verilog", "SPICE"]),
            (
                "recant-viz",
                &["SVG", "multi-architecture", "render_sobol_tornado_svg"],
            ),
            ("recant-onnx", &["parked-weight TCN", "RevTransformer"]),
            (
                "recant-emu",
                &[
                    "Rust library",
                    "call-stack flamegraphs",
                    "StackProfile::to_flamegraph_svg",
                ],
            ),
            (
                "recant-workloads",
                &["`native_bench` example", "C99", "1.0x"],
            ),
        ] {
            let label = format!("`{name}`");
            let line = workspace
                .lines()
                .find(|line| line.contains(&label))
                .unwrap_or_else(|| panic!("missing workspace crate {name}"));
            for term in terms {
                assert!(line.contains(term), "{name} missing {term}");
            }
        }
        let cli = rest.split_once("\n## ").unwrap().0;
        for term in [
            "recant targets [--json]",
            "recant cost",
            "recant netlist",
            "--opt",
            "--target-arch",
            "recant bench FILE.rc --engine native --against REF.c",
        ] {
            assert!(cli.contains(term), "CLI missing {term}");
        }
        assert!(!cli.contains("flamegraph"));
    }
}

#[test]
#[ignore = "audit: periodic CLI completions/man/onboarding parity"]
fn root_skill_md_and_llms_txt_stay_in_exact_sync_with_live_compiler_tables() {
    let repo = root();
    let summary = check_sync(&repo).expect("SKILL.md and llms.txt match live compiler tables");
    let skill = fs::read_to_string(repo.join("SKILL.md")).expect("read root SKILL.md");
    let llms = fs::read_to_string(repo.join("llms.txt")).expect("read root llms.txt");

    assert_eq!(
        skill,
        render_skill_md(&repo).expect("render SKILL.md"),
        "SKILL.md drifted from generator"
    );
    assert_eq!(
        llms,
        render_llms_txt(&repo).expect("render llms.txt"),
        "llms.txt drifted from generator"
    );

    assert_eq!(summary.commands, COMMANDS.len());
    assert_eq!(summary.diagnostics, CODES.len());
    assert_eq!(summary.laws, LAWS.len());

    for spec in COMMANDS {
        let cmd = format!("`recant {}`", spec.name);
        assert!(skill.contains(&cmd), "SKILL.md missing {cmd}");
        assert!(llms.contains(&cmd), "llms.txt missing {cmd}");
    }
    for reference in [&skill, &llms] {
        for term in [
            "recant editions [--json]",
            "recant targets [--json]",
            "recant.targets.v1",
            "--target-arch",
            "`rtwo`",
            "simd<T, N>",
            "`qmul`",
            "`q16`",
            "`q32`",
            "`law`",
            "`proof`",
            "`pub`",
            "`needs`",
            "`fails`",
            "`<T>`",
            "`trait`",
            "`impl`",
            "[A] marks the analytical R-MIR static model",
            "[I] UNCALIBRATED marks physical preset estimates",
        ] {
            assert!(
                reference.contains(term),
                "missing {term} in agent reference"
            );
        }
    }
    for code in CODES {
        let id = code.code.id();
        assert!(skill.contains(&id), "SKILL.md missing diagnostic {id}");
        assert!(llms.contains(&id), "llms.txt missing diagnostic {id}");
    }
    for val in flag_values("lint", "--rule") {
        assert!(skill.contains(val), "SKILL.md missing lint rule {val}");
        assert!(llms.contains(val), "llms.txt missing lint rule {val}");
    }
    for law in LAWS {
        assert!(skill.contains(law.id), "SKILL.md missing law {}", law.id);
        assert!(llms.contains(law.id), "llms.txt missing law {}", law.id);
    }
    let stdlib = collect_stdlib(&repo).expect("collect stdlib");
    assert_eq!(summary.stdlib_modules, stdlib.len());
    assert!(!stdlib.is_empty());
    let qgemm = stdlib
        .iter()
        .find(|m| m.import_path == "std/qgemm.rc")
        .expect("std/qgemm.rc in stdlib");
    assert_eq!(qgemm.edition, "2027", "std/qgemm.rc must be Edition 2027");
    let ed27_count = stdlib.iter().filter(|m| m.edition == "2027").count();
    let ed26_count = stdlib.iter().filter(|m| m.edition == "2026").count();
    assert!(
        skill.contains(&format!("### Edition 2027 Modules ({ed27_count})")),
        "missing Edition 2027 count header"
    );
    assert!(
        skill.contains(&format!("### Edition 2026 Modules ({ed26_count})")),
        "missing Edition 2026 count header"
    );
    assert!(
        llms.contains("- `std/qgemm.rc` (edition 2027):"),
        "llms.txt misclassified std/qgemm.rc"
    );
    let exit_table = skill
        .split("### Exit Codes\n\n")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .expect("Exit Codes table in SKILL.md");
    for row in exit_table.lines().filter(|l| l.starts_with("| `")) {
        let mut depth = 0i32;
        for ch in row.chars() {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                assert!(depth >= 0, "unmatched `)` in Exit Codes row: {row}");
            }
        }
        assert_eq!(depth, 0, "unclosed `(` in Exit Codes row: {row}");
    }
    for module in &stdlib {
        assert!(
            skill.contains(&module.import_path),
            "SKILL.md missing stdlib module {}",
            module.import_path
        );
        assert!(
            llms.contains(&module.import_path),
            "llms.txt missing stdlib module {}",
            module.import_path
        );
    }

    let mut checked_blocks = 0usize;
    let mut current: Option<String> = None;
    for line in skill.lines() {
        match (&mut current, line.trim_end()) {
            (None, "```recant") => current = Some(String::new()),
            (Some(src), "```") => {
                let tmp = Temp::with("skill-example.rc", src);
                let p = tmp.path().to_str().expect("UTF-8");
                ok_out(recant(&["check", p]));
                ok_out(recant(&["test", p, "--engine", "both"]));
                checked_blocks += 1;
                current = None;
            }
            (Some(src), text) => {
                src.push_str(text);
                src.push('\n');
            }
            (None, _) => {}
        }
    }
    assert!(current.is_none(), "unclosed recant fence in SKILL.md");
    assert!(checked_blocks >= 1, "expected runnable example in SKILL.md");

    let gen_check = Command::new(env!("CARGO_BIN_EXE_recant-agent-docs"))
        .args(["SKILL.md", "llms.txt", "--check"])
        .current_dir(&repo)
        .output()
        .expect("run recant-agent-docs --check");
    assert!(
        gen_check.status.success(),
        "recant-agent-docs --check failed: {gen_check:?}"
    );
}

#[test]
#[ignore = "audit: periodic CLI completions/man/onboarding parity"]
fn init_agent_scaffolds_checkable_testable_edition_2027_project() {
    let dir = TempDir::new("init-agent");
    let proj = dir.path().join("agent_app");
    let proj_str = proj.to_str().expect("UTF-8");

    let out = ok_out(recant(&["init", proj_str, "--agent", "--json"]));
    let parsed = parse_json(&out);
    assert_eq!(parsed.at("schema").as_str(), "recant.init.v1");
    assert!(parsed.at("ok").as_bool());
    assert!(parsed.at("agent").as_bool());
    assert_eq!(parsed.at("edition").as_str(), "2027");
    assert_eq!(parsed.at("template").as_str(), "minimal");
    assert_eq!(
        parsed.at("files").strs(),
        [
            "AGENTS.md",
            "SKILL.md",
            "recant.toml",
            "src/main.rc",
            "tests/starter.rc",
        ]
    );

    let agents_md = fs::read_to_string(proj.join("AGENTS.md")).expect("AGENTS.md");
    let skill_md = fs::read_to_string(proj.join("SKILL.md")).expect("SKILL.md");
    assert!(agents_md.contains("recant fix --check --json"));
    assert!(agents_md.contains("recant debug <file.rc> --rpc"));
    assert!(skill_md.contains("edition \"2027\""));
    assert!(skill_md.contains("recant debug FILE.rc --rpc"));

    ok_out(recant_in(
        &proj,
        &["check", "src/main.rc", "tests/starter.rc"],
    ));
    let test_out = ok_out(recant_in(&proj, &["test", "--engine", "both", "--opt"]));
    assert!(test_out.contains("PASS  2 files (0 failed)"), "{test_out}");
    ok_out(recant_in(&proj, &["fmt", "--check"]));
    ok_out(recant_in(&proj, &["lint", "src", "tests"]));
    let fix_check = ok_out(recant_in(&proj, &["fix", "--check", "--json"]));
    let fix_json = parse_json(&fix_check);
    assert!(fix_json.at("ok").as_bool());
    assert_eq!(fix_json.at("files_scanned").as_i128(), 2);
    assert_eq!(fix_json.at("files_changed").as_i128(), 0);
    ok_out(recant_in(
        &proj,
        &["doc", "src/main.rc", "tests/starter.rc", "--check"],
    ));

    let lib_proj = dir.path().join("agent_lib");
    let lib_str = lib_proj.to_str().expect("UTF-8");
    let lib_out = ok_out(recant(&[
        "init",
        lib_str,
        "--template",
        "lib",
        "--agent",
        "--json",
    ]));
    let lib_json = parse_json(&lib_out);
    assert_eq!(
        lib_json.at("files").strs(),
        [
            "AGENTS.md",
            "SKILL.md",
            "recant.toml",
            "src/lib.rc",
            "src/main.rc",
            "tests/roundtrip.rc",
        ]
    );
    ok_out(recant_in(&lib_proj, &["test", "--engine", "both"]));
    ok_out(recant_in(&lib_proj, &["fix", "--check"]));

    let bad_ed = dir.path().join("bad_ed");
    let r = recant(&[
        "init",
        bad_ed.to_str().expect("UTF-8"),
        "--agent",
        "--edition",
        "2026",
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("--agent requires edition"), "{r:?}");
    assert!(!bad_ed.exists());

    let dup = dir.path().join("dup");
    let r = recant(&["init", dup.to_str().expect("UTF-8"), "--agent", "--agent"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("given twice"), "{r:?}");

    let existing = dir.path().join("existing_agents");
    fs::create_dir_all(&existing).expect("mkdir");
    fs::write(existing.join("AGENTS.md"), "keep\n").expect("write AGENTS.md");
    let r = recant(&["init", existing.to_str().expect("UTF-8"), "--agent"]);
    assert_eq!(r.code, Exit::Io, "{r:?}");
    assert!(r.err.contains("AGENTS.md already exists"), "{r:?}");
    assert_eq!(
        fs::read_to_string(existing.join("AGENTS.md")).expect("read"),
        "keep\n"
    );
    assert!(!existing.join("recant.toml").exists());
    assert!(!existing.join("SKILL.md").exists());
}

fn find_check<'a>(doc: &'a crate::script_flag::Json, name: &str) -> &'a crate::script_flag::Json {
    doc.at("checks")
        .as_arr()
        .iter()
        .find(|c| c.at("name").as_str() == name)
        .unwrap_or_else(|| panic!("missing doctor check `{name}` in {doc:?}"))
}

#[test]
#[ignore = "audit: periodic CLI completions/man/onboarding parity"]
fn doctor_agent_verifies_repo_sync_and_project_readiness_and_catches_drift() {
    let repo = root();
    let out = recant_in(&repo, &["doctor", "--agent", "--json"]);
    assert!(out.err.is_empty(), "{out:?}");
    let doc = parse_json(&out.out);
    let agent_docs = find_check(&doc, "agent_docs");
    assert_eq!(agent_docs.at("status").as_str(), "ok", "{agent_docs:?}");
    assert!(agent_docs.at("required").as_bool());
    assert!(
        agent_docs.at("version").as_str().starts_with("in sync ("),
        "{agent_docs:?}"
    );
    let agent_rpc = find_check(&doc, "agent_rpc");
    assert_eq!(agent_rpc.at("status").as_str(), "ok", "{agent_rpc:?}");
    assert_eq!(agent_rpc.at("version").as_str(), "debug-rpc-v1, fix-v1");

    let scratch = TempDir::new("doctor-agent-proj");
    let proj = scratch.path().join("app");
    ok_out(recant(&["init", proj.to_str().expect("UTF-8"), "--agent"]));
    let proj_str = proj.to_str().expect("UTF-8");

    let ok_proj = recant_in(
        scratch.path(),
        &["doctor", "--project", proj_str, "--agent", "--json"],
    );
    assert!(ok_proj.err.is_empty(), "{ok_proj:?}");
    let proj_doc = parse_json(&ok_proj.out);
    assert_eq!(
        find_check(&proj_doc, "agent_docs").at("status").as_str(),
        "ok"
    );
    assert_eq!(
        find_check(&proj_doc, "agent_rpc").at("status").as_str(),
        "ok"
    );

    let cwd_proj = recant_in(&proj, &["doctor", "--agent", "--json"]);
    assert!(cwd_proj.err.is_empty(), "{cwd_proj:?}");
    let cwd_doc = parse_json(&cwd_proj.out);
    let cwd_docs_check = find_check(&cwd_doc, "agent_docs");
    assert_eq!(cwd_docs_check.at("status").as_str(), "ok");
    assert_eq!(
        cwd_docs_check.at("path").as_str(),
        proj.join("SKILL.md").to_str().expect("UTF-8"),
        "cwd project SKILL.md must take precedence over repo checkout binary ancestor"
    );

    fs::write(proj.join("SKILL.md"), "stale\n").expect("corrupt SKILL.md");
    let drifted = recant_in(
        scratch.path(),
        &["doctor", "--project", proj_str, "--agent", "--json"],
    );
    assert_eq!(drifted.code, Exit::Diagnostics, "{drifted:?}");
    let drift_doc = parse_json(&drifted.out);
    assert_eq!(
        find_check(&drift_doc, "agent_docs").at("status").as_str(),
        "mismatch"
    );

    fs::remove_file(proj.join("AGENTS.md")).expect("remove AGENTS.md");
    let missing = recant_in(scratch.path(), &["doctor", "--project", proj_str, "--json"]);
    assert_eq!(missing.code, Exit::Diagnostics, "{missing:?}");
    let miss_doc = parse_json(&missing.out);
    assert_eq!(
        find_check(&miss_doc, "agent_docs").at("status").as_str(),
        "missing"
    );

    let fake_repo = scratch.path().join("fake-repo");
    fs::create_dir_all(fake_repo.join("spec/lang/examples/scoped")).expect("mkdir");
    fs::write(fake_repo.join("Cargo.toml"), "[workspace]\n").expect("Cargo.toml");
    fs::copy(
        repo.join("spec/lang/examples/scoped/bits.rc"),
        fake_repo.join("spec/lang/examples/scoped/bits.rc"),
    )
    .expect("copy bits.rc");
    fs::write(fake_repo.join("SKILL.md"), "drifted\n").expect("write drifted SKILL.md");
    fs::write(fake_repo.join("llms.txt"), "drifted\n").expect("write drifted llms.txt");
    let fake_out = recant_in(&fake_repo, &["doctor", "--agent", "--json"]);
    assert_eq!(fake_out.code, Exit::Diagnostics, "{fake_out:?}");
    let fake_doc = parse_json(&fake_out.out);
    let fake_check = find_check(&fake_doc, "agent_docs");
    assert_eq!(
        fake_check.at("status").as_str(),
        "mismatch",
        "{fake_check:?}"
    );
    assert!(
        fake_check.at("hint").as_str().contains("out of sync"),
        "{fake_check:?}"
    );

    let _ = Path::new(proj_str);
    let dup = recant(&["doctor", "--agent", "--agent"]);
    assert_eq!(dup.code, Exit::Usage, "{dup:?}");
}
