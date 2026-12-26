//! Real-workspace tests for `recant-viz --arch`: workspace scanner,
//! layered DAG layout, transitive reduction, clustering, feedback cycle
//! edges, strict XML SVGs, byte-for-byte determinism, and CLI flags.

use std::path::{Path, PathBuf};
use std::process::Command;

use recant_viz::arch_layout::{DagEdgeInput, DagNodeInput, layout};
use recant_viz::arch_lex::count_rust_code_lines;
use recant_viz::arch_page;
use recant_viz::arch_rust::CLUSTER_THRESHOLD;
use recant_viz::arch_scan::{find_workspace_root, scan_workspace};
use recant_viz::arch_view::{crate_layout, crate_svg, workspace_layout, workspace_svg};

use crate::xml::parse;

const BIN: &str = env!("CARGO_BIN_EXE_recant-viz");

fn repo_root() -> PathBuf {
    find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Check clustered and flat module graphs, including grouped imports
/// and modules with both a source file and a subdirectory.
#[test]
fn scans_real_recant_workspace_and_clusters_large_crates() {
    let root = repo_root();
    let arch = scan_workspace(&root, false).unwrap();
    assert_eq!(arch.workspace_name, "recant");
    assert!(arch.crates.len() >= 24, "got {} crates", arch.crates.len());
    assert!(arch.total_files > 500);
    assert!(arch.total_loc > 100_000);

    let ws = workspace_layout(&arch).unwrap();
    assert_eq!(ws.back_edges, 0, "workspace crate graph must be acyclic");
    assert!(
        ws.reduced_edges < ws.forward_edges,
        "transitive reduction must drop redundant crate edges ({} vs {})",
        ws.reduced_edges,
        ws.forward_edges
    );

    let grouped = arch.crates.iter().find(|c| c.name == "recant-viz").unwrap();
    assert!(grouped.raw_module_count > CLUSTER_THRESHOLD);
    assert!(grouped.clustered);
    assert!(grouped.modules.len() < grouped.raw_module_count);
    assert_eq!(crate_layout(grouped).unwrap().back_edges, 0);

    let flat = scan_workspace(&root, true).unwrap();
    let viz = flat.crates.iter().find(|c| c.name == "recant-viz").unwrap();
    assert!(!viz.clustered);
    assert_eq!(viz.modules.len(), grouped.raw_module_count);
    let viz_mods: Vec<&str> = viz.modules.iter().map(|m| m.name.as_str()).collect();
    for expected in [
        "arch_scan",
        "arch_layout",
        "arch_view",
        "arch_page",
        "gals_wdm_svg",
        "tank_transient_svg",
        "yield_hybrid_svg",
        "multiarch_dashboard",
        "markup",
        "palette",
    ] {
        assert!(
            viz_mods.contains(&expected),
            "missing module {expected} in {viz_mods:?}"
        );
    }
    let viz_laid = crate_layout(viz).unwrap();
    assert_eq!(
        viz_laid.back_edges, 0,
        "recant-viz modules should be acyclic"
    );

    let spice = arch
        .crates
        .iter()
        .find(|c| c.name == "recant-spice")
        .unwrap();
    assert!(spice.raw_module_count > CLUSTER_THRESHOLD);
    assert!(spice.clustered);
    assert!(spice.modules.len() < spice.raw_module_count);

    let spice_flat = flat
        .crates
        .iter()
        .find(|c| c.name == "recant-spice")
        .unwrap();
    assert!(!spice_flat.clustered);
    assert_eq!(spice_flat.modules.len(), spice_flat.raw_module_count);

    let mir = arch.crates.iter().find(|c| c.name == "recant-mir").unwrap();
    let interp = mir.modules.iter().find(|m| m.name == "interp").unwrap();
    assert!(
        interp.files > 1,
        "recant-mir::interp has both interp.rs and interp/*.rs, got {} files",
        interp.files
    );

    let baseline = flat
        .crates
        .iter()
        .find(|c| c.name == "recant-baseline")
        .unwrap();
    let md = baseline
        .modules
        .iter()
        .find(|m| m.name == "markdown")
        .unwrap();
    assert!(
        md.deps.iter().any(|d| d == "suite") && md.deps.iter().any(|d| d == "workload"),
        "expected grouped crate::{{suite, workload}} edges on recant-baseline::markdown, got {:?}",
        md.deps
    );
    let tgate_tau = spice_flat
        .modules
        .iter()
        .find(|m| m.name == "tgate_tau")
        .unwrap();
    assert!(
        tgate_tau.deps.iter().any(|d| d == "asap7") && tgate_tau.deps.iter().any(|d| d == "pex_tg"),
        "expected grouped crate::{{asap7, pex_tg}} edges on recant-spice::tgate_tau, got {:?}",
        tgate_tau.deps
    );

    let arch_page = viz.modules.iter().find(|m| m.name == "arch_page").unwrap();
    for dep in [
        "arch_assets",
        "arch_layout",
        "arch_scan",
        "arch_view",
        "markup",
        "palette",
    ] {
        assert!(
            arch_page.deps.iter().any(|d| d == dep),
            "recant-viz::arch_page missing dep {dep} in {:?}",
            arch_page.deps
        );
    }
    let arch_scan = viz.modules.iter().find(|m| m.name == "arch_scan").unwrap();
    assert!(
        arch_scan.deps.iter().any(|d| d == "arch_rust"),
        "recant-viz::arch_scan missing dep arch_rust in {:?}",
        arch_scan.deps
    );
}

#[test]
fn code_line_counter_handles_char_literals_and_raw_strings() {
    let sample = concat!(
        "// comment\n",
        "let q = '\"';\n",
        "let b = b'\"';\n",
        "let r = r#\"line1\n",
        "line2\"#;\n",
        "let c = cr#\"c1\n",
        "// not a comment\n",
        "\"#;\n",
        "// trailing comment\n",
    );
    assert_eq!(count_rust_code_lines(sample), 7);
}

#[test]
fn svgs_are_strict_xml_with_exact_data_attributes() {
    let arch = scan_workspace(&repo_root(), false).unwrap();
    let ws_svg = workspace_svg(&arch).unwrap();
    let ws_root = parse(&ws_svg).unwrap();
    assert_eq!(ws_root.name, "svg");
    assert_eq!(ws_root.attr("data-view"), Some("arch-workspace"));
    assert_eq!(
        ws_root.attr("data-nodes"),
        Some(arch.crates.len().to_string().as_str())
    );
    assert!(
        !ws_svg.contains("url("),
        "geometric arrowheads need no url()"
    );

    for name in ["recant-viz", "recant-mir", "recant-spice", "recant-smt"] {
        let krate = arch.crates.iter().find(|c| c.name == name).unwrap();
        let svg = crate_svg(krate).unwrap();
        let root = parse(&svg).unwrap();
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("data-view"), Some("arch-crate"));
        assert_eq!(root.attr("data-subject"), Some(name));
        assert!(!svg.contains("url("));
    }
}

#[test]
fn layout_breaks_cycles_deterministically_and_tags_feedback_edges() {
    let node = |id: &str| DagNodeInput {
        id: id.to_string(),
        title: id.to_string(),
        subtitle: "1 file".to_string(),
        metric: "10".to_string(),
        slot: 0,
        band: "compiler".to_string(),
        chips: Vec::new(),
        files: 1,
        loc: 10,
    };
    let nodes = vec![node("a"), node("b"), node("c")];
    let edges = vec![
        DagEdgeInput {
            from: "a".into(),
            to: "b".into(),
        },
        DagEdgeInput {
            from: "b".into(),
            to: "c".into(),
        },
        DagEdgeInput {
            from: "c".into(),
            to: "a".into(),
        },
        DagEdgeInput {
            from: "a".into(),
            to: "c".into(),
        },
    ];
    let laid = layout(nodes, &edges).unwrap();
    assert_eq!(laid.back_edges, 1);
    assert_eq!(laid.forward_edges, 3);
    assert_eq!(laid.reduced_edges, 2);
    assert!(
        laid.edges
            .iter()
            .any(|e| e.back && e.from == "c" && e.to == "a")
    );
}

#[test]
fn bitset_layout_reduces_transitive_edges_across_word_boundary() {
    let n = 72usize;
    let make_nodes = || -> Vec<DagNodeInput> {
        (0..n)
            .map(|i| {
                let id = format!("n{i:02}");
                DagNodeInput {
                    title: id.clone(),
                    id,
                    subtitle: "1 file".to_string(),
                    metric: "10".to_string(),
                    slot: 0,
                    band: "compiler".to_string(),
                    chips: Vec::new(),
                    files: 1,
                    loc: 10,
                }
            })
            .collect()
    };
    let num = |id: &str| id[1..].parse::<usize>().unwrap();

    let mut edges = Vec::new();
    for i in 0..n - 1 {
        edges.push(DagEdgeInput {
            from: format!("n{i:02}"),
            to: format!("n{:02}", i + 1),
        });
    }
    for (u, v) in [(0, 64), (0, 71), (3, 68), (63, 70)] {
        edges.push(DagEdgeInput {
            from: format!("n{u:02}"),
            to: format!("n{v:02}"),
        });
    }
    let laid = layout(make_nodes(), &edges).unwrap();
    assert_eq!(laid.back_edges, 0);
    assert_eq!(laid.forward_edges, (n - 1) + 4);
    assert_eq!(laid.reduced_edges, n - 1);
    for e in &laid.edges {
        assert_eq!(
            e.reduced,
            num(&e.to) == num(&e.from) + 1,
            "{} -> {}",
            e.from,
            e.to
        );
    }

    let mut rev_edges = Vec::new();
    for i in (1..n).rev() {
        rev_edges.push(DagEdgeInput {
            from: format!("n{i:02}"),
            to: format!("n{:02}", i - 1),
        });
    }
    for (u, v) in [(71, 0), (68, 3), (70, 63), (64, 0)] {
        rev_edges.push(DagEdgeInput {
            from: format!("n{u:02}"),
            to: format!("n{v:02}"),
        });
    }
    let rev = layout(make_nodes(), &rev_edges).unwrap();
    assert_eq!(rev.back_edges, 0);
    assert_eq!(rev.forward_edges, (n - 1) + 4);
    assert_eq!(rev.reduced_edges, n - 1);
    for e in &rev.edges {
        assert_eq!(
            e.reduced,
            num(&e.from) == num(&e.to) + 1,
            "{} -> {}",
            e.from,
            e.to
        );
    }
}

/// HTML5 ignores self-closing slashes on non-void elements like spans.
#[test]
fn arch_html_is_deterministic_and_self_contained() {
    let root = repo_root();
    let a = scan_workspace(&root, false).unwrap();
    let b = scan_workspace(&root, false).unwrap();
    let ha = arch_page::html(&a).unwrap();
    let hb = arch_page::html(&b).unwrap();
    assert_eq!(ha, hb);
    assert!(ha.starts_with("<!DOCTYPE html>\n<html lang=\"en\">"));
    for forbidden in ["https://", "@import", "src="] {
        assert!(!ha.contains(forbidden), "page must not contain {forbidden}");
    }
    let ns = "http://www.w3.org/2000/svg";
    assert_eq!(ha.matches("://").count(), ha.matches(ns).count());
    let mut rest = ha.as_str();
    while let Some(i) = rest.find("<span") {
        let end = rest[i..].find('>').unwrap();
        let tag = &rest[i..i + end + 1];
        assert!(!tag.ends_with("/>"), "HTML5 self-closed span: {tag}");
        rest = &rest[i + end + 1..];
    }

    let ca = arch_page::crate_html(&a, "recant-mir").unwrap();
    let cb = arch_page::crate_html(&b, "recant-mir").unwrap();
    assert_eq!(ca, cb);
    assert!(ca.contains("recant-mir internal module sub-DAG"));
    assert!(arch_page::crate_html(&a, "does-not-exist").is_err());
}

#[test]
fn cli_arch_mode_writes_workspace_and_crate_pages_and_refuses_bad_flags() {
    let root = repo_root();
    let out_ws = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("recant-arch-ws.html");
    let _ = std::fs::remove_file(&out_ws);
    let st = Command::new(BIN)
        .args([
            "--arch",
            "--root",
            root.to_str().unwrap(),
            "-o",
            out_ws.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let page = std::fs::read_to_string(&out_ws).unwrap();
    std::fs::remove_file(&out_ws).unwrap();
    assert!(page.contains("data-view=\"arch-workspace\""));
    assert!(page.contains("id=\"crate-recant-spice\""));

    let out_crate = Command::new(BIN)
        .args([
            "--arch",
            "--root",
            root.to_str().unwrap(),
            "--crate",
            "recant-viz",
        ])
        .output()
        .unwrap();
    assert!(
        out_crate.status.success(),
        "{}",
        String::from_utf8_lossy(&out_crate.stderr)
    );
    let cpage = String::from_utf8(out_crate.stdout).unwrap();
    assert!(cpage.contains("recant-viz internal module sub-DAG"));

    for bad in [
        &["--crate", "recant-viz"][..],
        &["--unclustered"],
        &["--arch", "--cycles", "8"],
        &["--arch", "--root"],
    ] {
        let out = Command::new(BIN).args(bad).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
    }
}
