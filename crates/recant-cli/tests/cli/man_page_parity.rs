#![doc = "Parity and groff checks for the generated man(7) pages (#1667)."]

use crate::support::{Temp, recant};
use recant_cli::args_flags::COMMANDS;
use recant_cli::exit::Exit;
use std::process::Command;

#[test]
fn recant_man_page_keeps_the_debugger_block_and_every_flag_summary() {
    let page = recant(&["man", "recant"]);
    assert_eq!((page.code, page.err.as_str()), (Exit::Ok, ""), "{page:?}");
    let text = page.out;
    assert!(
        text.contains(".SH DEBUGGER\n.nf\n"),
        "no .nf after DEBUGGER"
    );
    assert!(
        text.contains("\n.fi\n.SH EXIT STATUS\n"),
        "no .fi before EXIT STATUS"
    );
    assert!(
        !text.contains("Command option"),
        "fallback flag summary in man"
    );
    for (flag, summary) in [
        ("\\-\\-doc", "doc\\-tests in comments"),
        ("\\-\\-test", "doc\\-tests in documentation comments"),
        ("\\-\\-deny\\-missing\\-docs", "lacks doc comments"),
        ("\\-\\-save\\-baseline", "baseline JSON snapshot"),
        ("\\-\\-baseline", "saved recant.bench.v1 baseline"),
    ] {
        let label = [
            format!("\n.B {flag}\n"),
            format!("\n.BI {flag} \" VALUE\"\n"),
        ];
        let at = label
            .iter()
            .find_map(|l| text.find(l.as_str()).map(|i| i + l.len()))
            .unwrap_or_else(|| panic!("recant.1 has no entry for {flag}"));
        let line = text[at..].lines().next().unwrap_or_default();
        assert!(line.contains(summary), "recant.1 {flag}: {line}");
    }
    for spec in COMMANDS {
        for raw in spec.flags {
            let flag = raw.trim_end_matches('=').replace('-', "\\-");
            assert!(text.contains(&flag), "recant.1 missing `{flag}`");
        }
    }
}

#[test]
fn all_four_man_pages_render_without_groff_warnings() {
    let found = Command::new("groff").arg("--version").output();
    let installed = found.is_ok_and(|o| o.status.success());
    for tool in ["recant", "recant-emu", "recant-fmt", "recant-lsp"] {
        let page = recant(&["man", tool]);
        assert_eq!((page.code, page.err.as_str()), (Exit::Ok, ""), "{tool}");
        assert!(page.out.starts_with(".TH "), "{tool}: no .TH");
        if !installed {
            continue;
        }
        let file = Temp::with(&format!("{tool}.1"), &page.out);
        let ran = Command::new("groff")
            .args(["-man", "-ww", "-z"])
            .arg(file.path())
            .output()
            .expect("groff runs");
        assert!(
            ran.status.success() && ran.stderr.is_empty(),
            "groff -man -ww -z {tool}:\n{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}
