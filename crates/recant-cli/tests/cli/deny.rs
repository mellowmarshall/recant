//! The thermodynamic-loss gate (#52, #1015) on real programs, through the
//! real `recant` binary: `#[deny(thermodynamic_loss)]` and `recant analyze
//! --deny-thermodynamic-loss` pass a Tier A procedure (exit 0) and refuse
//! a Tier B one (exit 1, R-NRG-004) at its exact erasure and cost lines,
//! for people and as JSON, under the calibrated `stage2-10MHz` set:
//! - native: `scoped/signed.rc` (its `main` is under the attribute) and
//!   `chacha_quarter_round.rc` pass; `memory/burn.rc`'s burning run is
//!   refused by the flag, and by the attribute on its `main` in `recant
//!   analyze` and `recant check` (each `// run:` line);
//! - lifted RV32IM: ChaCha's quarter round (`kernels::chacha20::
//!   quarter_round`, PicoRV32-measured N_CMOS 25) passes; the AES S-box
//!   (`recant_workloads::aes128::sbox`, N_CMOS 103) is refused at the lines
//!   of `crates/recant-workloads/src/aes128.rs` its cost comes from.

use crate::analyze_lifted::kernels_ir;
use crate::lift_support::ir as lift_ir;
use crate::support::{Temp, TempDir, example, examples_dir, recant};
use recant_ast::diag::Code;
use recant_cli::exit::Exit;
use recant_syntax::attrs::DENY_LOSS;
use std::path::Path;

/// The 1-based line of `src` whose trimmed text is `text`.
fn line_of(src: &str, text: &str) -> u32 {
    let k = src.lines().position(|l| l.trim() == text);
    k.map(|k| k as u32 + 1).expect(text)
}

/// The number after the first `"key":` of `json`.
fn num(json: &str, key: &str) -> f64 {
    let at = json.find(&format!("\"{key}\":")).expect(key) + key.len() + 3;
    let end = json[at..].find([',', '}']).expect("an end") + at;
    json[at..end].parse().expect("a number")
}

/// The `"refusals"` of `analyze --json`'s `"deny"`, up to its `"levels"`.
fn refusals(json: &str) -> &str {
    let at = json.find("\"refusals\":[{").expect("a refusal");
    &json[at..json.find("\n\"levels\"").expect("levels")]
}

fn path(p: &Path) -> String {
    p.to_str().expect("UTF-8 path").to_string()
}

#[test]
fn tier_a_programs_pass_by_the_attribute_and_by_the_flag() {
    let signed = path(&examples_dir().join("scoped/signed.rc"));
    let r = recant(&["analyze", &signed]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let head = "thermodynamic loss (#[deny(thermodynamic_loss)] on main): PISA-T, stage2-10MHz (CALIBRATED): 1 governed, 0 refused\n  main: Tier A (M ";
    assert!(r.out.contains(head), "{}", r.out);
    assert!(r.out.ends_with("): passes\n"), "{}", r.out);
    let j = recant(&["analyze", &signed, "--json"]);
    assert_eq!(j.code, Exit::Ok, "{j:?}");
    let deny = "\"deny\":{\"flag\":false,\"attribute\":[\"main\"],\"level\":\"pisa\",\"set\":\"stage2-10MHz\",\"calibration\":\"CALIBRATED\",\"ok\":true,\"governed\":[{\"procedure\":\"main\",\"tier\":\"A\",";
    assert!(j.out.contains(deny), "{}", j.out);
    assert!(j.out.contains("\"refusals\":[]}"), "{}", j.out);
    assert!(num(&j.out[j.out.find(deny).expect("deny")..], "m_low") > 1.0);
    // check: every run line passes, so it prints what it would without it
    let c = recant(&["check", &signed]);
    assert_eq!((c.code, c.out.as_str(), c.err.as_str()), (Exit::Ok, "", ""));
    let qr = path(&examples_dir().join("chacha_quarter_round.rc"));
    let f = recant(&["analyze", &qr, "--deny-thermodynamic-loss"]);
    assert_eq!(f.code, Exit::Ok, "{f:?}");
    assert!(
        f.out
            .contains("thermodynamic loss (--deny-thermodynamic-loss: every procedure)"),
        "{}",
        f.out
    );
    assert!(f.out.contains("1 governed, 0 refused"), "{}", f.out);
}

/// `burn.rc` with its `main` under the attribute, on the blank line
/// before it, so every line keeps its number.
fn burn_denied() -> Temp {
    let src = example("memory/burn.rc");
    let at = "\n\nprocedure main\n";
    assert_eq!(src.matches(at).count(), 1);
    let with = format!("\n{DENY_LOSS}\nprocedure main\n");
    Temp::with("burn_denied.rc", &src.replacen(at, &with, 1))
}

#[test]
fn a_burning_run_is_refused_at_its_exact_lines_by_the_flag_and_the_attribute() {
    let burn = path(&examples_dir().join("memory/burn.rc"));
    let src = example("memory/burn.rc");
    let (b, main, cond) = (
        line_of(&src, "burn a"),
        line_of(&src, "procedure main"),
        line_of(&src, "if a == 0 then"),
    );
    let erasure = format!("erasure sites: line {b} `burn a`: rmir 1, pisa 2");
    let refused = format!(
        "{burn}: {} thermodynamic-loss: `main` is Tier B at PISA-T under stage2-10MHz (CALIBRATED): M ",
        Code::ThermodynamicLoss.id()
    );
    let r = recant(&[
        "analyze",
        &burn,
        "--store",
        "3,0",
        "--deny-thermodynamic-loss",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out.contains("1 governed, 1 refused\n  main: Tier B (M "),
        "{}",
        r.out
    );
    assert!(r.out.contains(&refused), "{}", r.out);
    assert!(r.out.contains(&erasure), "{}", r.out);
    let site = format!("site line {cond} `if a == 0 then`: if control");
    assert!(r.out.contains(&site), "{}", r.out);
    assert!(r.out.contains(Code::ThermodynamicLoss.hint()), "{}", r.out);
    let j = recant(&[
        "analyze",
        &burn,
        "--store",
        "3,0",
        "--deny-thermodynamic-loss",
        "--json",
    ]);
    assert_eq!(j.code, Exit::Diagnostics, "{j:?}");
    let refusal = refusals(&j.out);
    assert!(j.out.contains("\"ok\":false,"), "{}", j.out);
    assert!(
        refusal.contains(
            "\"code\":\"R-NRG-004\",\"name\":\"thermodynamic-loss\",\"procedure\":\"main\","
        ),
        "{refusal}"
    );
    assert!(num(refusal, "m_high") < 1.0, "{refusal}");
    assert!(
        refusal.contains("\"eta_breakeven\":{\"lo\":\"never\",\"hi\":\"never\""),
        "{refusal}"
    );
    let es = format!(
        "\"erasure_sites\":[{{\"line\":{b},\"text\":\"burn a\",\"rust\":null,\"rmir\":1,\"pisa\":2}}]"
    );
    assert!(refusal.contains(&es), "{refusal}");
    assert!(
        refusal.contains(&format!("{{\"line\":{cond},\"text\":\"if a == 0 then\"")),
        "{refusal}"
    );
    assert!(refusal.contains("\"laws\":[\"L5\"]"), "{refusal}");
    // no flag, no attribute: no gate
    let plain = recant(&["analyze", &burn, "--store", "3,0", "--json"]);
    assert_eq!(plain.code, Exit::Ok, "{plain:?}");
    assert!(plain.out.contains("\"deny\":null,"), "{}", plain.out);

    // the attribute alone, in analyze: the burning run is refused, the
    // run that skips the burn has no forward step, so no figure
    let t = burn_denied();
    let f = path(t.path());
    let a = recant(&["analyze", &f, "--store", "3,0"]);
    assert_eq!(a.code, Exit::Diagnostics, "{a:?}");
    assert!(
        a.out.contains("(#[deny(thermodynamic_loss)] on main)"),
        "{}",
        a.out
    );
    assert!(a.out.contains(&erasure), "{}", a.out);
    let z = recant(&["analyze", &f]);
    assert_eq!(z.code, Exit::Ok, "{z:?}");
    assert!(
        z.out.contains("  main: -: not judged: no figure\n"),
        "{}",
        z.out
    );

    // and in check: one diagnostic, at `main`, for the run line that burns
    let c = recant(&["check", &f]);
    assert_eq!((c.code, c.out.as_str()), (Exit::Diagnostics, ""), "{c:?}");
    let want = format!(
        "{f}:{main}:11: R-NRG-004 thermodynamic-loss: on the run from [0x3, 0x0]: `main` is Tier B at PISA-T under stage2-10MHz (CALIBRATED)"
    );
    assert!(c.err.starts_with(&want), "{}", c.err);
    assert!(c.err.contains(&erasure), "{}", c.err);
    assert_eq!(c.err.lines().count(), 1, "{}", c.err);
    let cj = recant(&["check", &f, "--json"]);
    assert_eq!(cj.code, Exit::Diagnostics, "{cj:?}");
    assert!(cj.out.starts_with("[\n{\"code\":\"R-NRG-004\",\"name\":\"thermodynamic-loss\",\"severity\":\"error\",\"message\":\"on the run from [0x3, 0x0]: "), "{}", cj.out);
    let pos = format!("\"line\":{main},\"column\":11,\"expected\":[],\"hint\":");
    assert!(cj.out.contains(&pos), "{}", cj.out);
    assert!(cj.out.contains("\"laws\":[\"L5\"]}"), "{}", cj.out);
    // --params picks the set the gate judges under
    let mhz = "crates/recant-energy/params/stage2_1mhz.params";
    let p = crate::support::recant_in(&crate::support::root(), &["check", &f, "--params", mhz]);
    assert_eq!(p.code, Exit::Diagnostics, "{p:?}");
    assert!(
        p.err.contains("under stage2-1MHz (UNCALIBRATED)"),
        "{}",
        p.err
    );
}

/// `crates/recant-workloads/src/aes128.rs` alone as the crate
/// `recant_workloads` for RV32IM, with debug info, as the scorecard
/// compiles the workloads.
fn aes_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        lift_ir::cached_build(
            "deny-aes128-d2",
            &[
                b"recant_workloads".as_slice(),
                recant_lift::llvm::RUSTC_TARGET.as_bytes(),
                &[2u8],
            ],
            || {
                let dir = TempDir::new("deny-aes128");
                let src = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../recant-workloads/src/aes128.rs")
                    .canonicalize()
                    .expect("aes128.rs");
                let lib = dir.path().join("lib.rs");
                std::fs::write(
                    &lib,
                    format!("#![no_std]\n#[path = {src:?}]\npub mod aes128;\n"),
                )
                .expect("lib.rs");
                lift_ir::compile_crate_default(&path(&lib), "recant_workloads", 2)
            },
        )
    })
}

#[test]
fn lifted_quarter_round_passes_and_lifted_sbox_is_refused_at_its_rust_lines() {
    let k = Temp::with("deny-kernels.ll", kernels_ir(2));
    let kf = path(k.path());
    let qr = "kernels::chacha20::quarter_round";
    let store = "0x11111111,0x1020304,0x9b8d6f43,0x1234567";
    let deny = "--deny-thermodynamic-loss";
    let a = recant(&[
        "analyze",
        &kf,
        "--lift",
        qr,
        "--store",
        store,
        "--cmos-ops",
        "25",
        deny,
    ]);
    assert_eq!(a.code, Exit::Ok, "{a:?}");
    assert!(
        a.out
            .contains(&format!("1 governed, 0 refused\n  {qr}: Tier A (M ")),
        "{}",
        a.out
    );

    let t = Temp::with("deny-aes128.ll", aes_ir());
    let f = path(t.path());
    let sbox = "recant_workloads::aes128::sbox";
    let args = [
        "analyze",
        &f,
        "--lift",
        sbox,
        "--store",
        "0x53",
        "--cmos-ops",
        "103",
    ];
    assert_eq!(recant(&args).code, Exit::Ok);
    let r = recant(&[&args[..], &[deny]].concat());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let refused = format!(
        "R-NRG-004 thermodynamic-loss: `{sbox}` is Tier B at PISA-T under stage2-10MHz (CALIBRATED)"
    );
    assert!(r.out.contains(&refused), "{}", r.out);
    assert!(
        r.out.contains("no erasure site (0 burn steps)"),
        "{}",
        r.out
    );
    let j = recant(&[&args[..], &[deny, "--json"]].concat());
    assert_eq!(j.code, Exit::Diagnostics, "{j:?}");
    let refusal = refusals(&j.out);
    assert!(
        refusal.contains(&format!("\"procedure\":\"{sbox}\"")),
        "{refusal}"
    );
    assert!(num(refusal, "m_high") < 1.0, "{refusal}");
    // each named Rust line is a line of the S-box's own code: `gmul`,
    // `ginv` and `sbox`, before the table built from it
    let rs = example_text("../recant-workloads/src/aes128.rs");
    let first = line_of_prefix(&rs, "pub const fn gmul");
    let last = line_of_prefix(&rs, "pub const SBOX");
    let key = "\"rust\":\"crates/recant-workloads/src/aes128.rs:";
    let lines: Vec<u32> = (refusal.match_indices(key))
        .map(|(i, _)| {
            let rest = &refusal[i + key.len()..];
            rest[..rest.find('"').expect("end")]
                .parse()
                .expect("a line")
        })
        .collect();
    assert!(!lines.is_empty(), "{refusal}");
    for n in lines {
        assert!((first..last).contains(&n), "aes128.rs:{n}: {refusal}");
        assert!(
            r.out
                .contains(&format!("(crates/recant-workloads/src/aes128.rs:{n})"))
        );
    }
}

#[test]
fn attribute_on_a_later_procedure_works_in_analyze_and_check() {
    for (rel, name) in [
        ("memory/call_memory.rc", "call_memory_denied.rc"),
        ("rec_in_loop.rc", "rec_in_loop_denied.rc"),
    ] {
        let src = example(rel);
        let with = src.replacen(
            "\n\nprocedure main\n",
            &format!("\n{DENY_LOSS}\nprocedure main\n"),
            1,
        );
        assert_ne!(with, src, "{rel}");
        let t = Temp::with(name, &with);
        let f = path(t.path());
        let a = recant(&["analyze", &f]);
        assert!(
            a.out
                .contains("thermodynamic loss (#[deny(thermodynamic_loss)] on main):"),
            "{rel}: {a:?}"
        );
        assert!(a.out.contains("1 governed,"), "{rel}: {a:?}");
        assert!(!a.err.contains("R-SYN-001"), "{rel}: {a:?}");
        let c = recant(&["check", &f]);
        assert!(!c.err.contains("R-SYN-001"), "{rel}: {c:?}");
        assert!(!c.out.contains("R-SYN-001"), "{rel}: {c:?}");
    }
}

#[test]
fn a_malformed_run_line_fails_check_instead_of_passing_the_deny_gate() {
    let src = example("memory/burn.rc");
    let with = format!(
        "{}\n// run: bad\n",
        src.replacen(
            "\n\nprocedure main\n",
            &format!("\n{DENY_LOSS}\nprocedure main\n"),
            1
        )
    );
    let t = Temp::with("burn_bad_run.rc", &with);
    let f = path(t.path());
    let c = recant(&["check", &f, "--json"]);
    assert_eq!(c.code, Exit::Usage, "{c:?}");
    assert!(c.out.is_empty(), "{}", c.out);
    assert!(c.err.contains("START -> RESULT"), "{}", c.err);
}

#[test]
fn deny_attribute_does_not_prefix_match_unrelated_double_underscore_procedures() {
    let src = format!(
        "\
// run: [3, 0] -> [0, 1] with horizon
a b

{DENY_LOSS}
procedure foo
  skip

procedure foo__other
  if a == 0 then
    skip
  else
    b += 1;
    burn a
  fi 0

procedure main
  call foo;
  call foo__other
"
    );
    let t = Temp::with("deny_prefix_plain.rc", &src);
    let f = path(t.path());
    let c = recant(&["check", &f, "--json"]);
    assert_eq!((c.code, c.out.as_str()), (Exit::Ok, "[]\n"), "{c:?}");
    let a = recant(&["analyze", &f, "--store", "3,0", "--json"]);
    assert_eq!(a.code, Exit::Ok, "{a:?}");
    assert!(a.out.contains("\"ok\":true"), "{}", a.out);
    assert!(
        a.out.contains("\"governed\":[{\"procedure\":\"foo\","),
        "{}",
        a.out
    );

    let param_src = format!(
        "\
// run: [3, 0] -> [0, 1] with horizon
a b

{DENY_LOSS}
procedure foo(x)
  skip

procedure foo__a
  if a == 0 then
    skip
  else
    b += 1;
    burn a
  fi 0

procedure main
  call foo(a);
  call foo__a
"
    );
    let t2 = Temp::with("deny_prefix_param.rc", &param_src);
    let f2 = path(t2.path());
    let c2 = recant(&["check", &f2, "--json"]);
    assert_eq!((c2.code, c2.out.as_str()), (Exit::Ok, "[]\n"), "{c2:?}");
    let a2 = recant(&["analyze", &f2, "--store", "3,0", "--json"]);
    assert_eq!(a2.code, Exit::Ok, "{a2:?}");
    assert!(
        a2.out
            .contains("\"governed\":[{\"procedure\":\"foo__a_1\","),
        "{}",
        a2.out
    );

    let burn_param = format!(
        "\
// run: [3, 0] -> [0, 1] with horizon
a b

{DENY_LOSS}
procedure bar(x)
  if x == 0 then
    skip
  else
    b += 1;
    burn x
  fi 0

procedure main
  call bar(a)
"
    );
    let t3 = Temp::with("deny_param_burn.rc", &burn_param);
    let f3 = path(t3.path());
    let c3 = recant(&["check", &f3, "--json"]);
    assert_eq!(c3.code, Exit::Diagnostics, "{c3:?}");
    assert!(c3.out.contains("\"code\":\"R-NRG-004\""), "{}", c3.out);
    assert!(c3.out.contains("`bar__a` is Tier B"), "{}", c3.out);
}

/// A file of the workspace, from this crate.
fn example_text(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).expect(rel)
}

/// The 1-based line of `src` that starts with `text`.
fn line_of_prefix(src: &str, text: &str) -> u32 {
    let k = src.lines().position(|l| l.starts_with(text));
    k.map(|k| k as u32 + 1).expect(text)
}
