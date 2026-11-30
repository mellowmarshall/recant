//! spec/engine/APPS.md (#963): the committed file is the live render of
//! every Track 5 app section byte for byte, each section carries its
//! UNCALIBRATED labels and its [I] disclosures, the index counts its rows,
//! and MODEL.md is still the live render of `report::render`.

use recant_engine::apps_report::{self, ONNX_MODELS};
use recant_engine::apps_vib::NOT_PRICED as QCNN_NOT_PRICED;
use recant_engine::apps_vib_onnx::NOT_PRICED as ONNX_NOT_PRICED;
use recant_engine::prices::{Prices, Tables};
use recant_engine::report;

const APPS_MD: &str = include_str!("../../../../spec/engine/APPS.md");
const MODEL_MD: &str = include_str!("../../../../spec/engine/MODEL.md");

#[test]
fn apps_md_is_the_live_render_with_every_disclosure() {
    let t = Tables::committed().expect("tables");
    let prices = Prices::all(&t).expect("prices");
    let secs = apps_report::sections(&t, &prices).expect("sections");
    let md = apps_report::markdown(&prices, &secs);
    assert_eq!(md, APPS_MD, "spec/engine/APPS.md is stale");
    assert!(md.starts_with(
        "<!-- GENERATED from crates/recant-engine by recant-engine-report --apps; do not edit -->\n"
    ));
    let heads = [
        "## App A: orbital compute ledger (#42)",
        "## App B: 3D-stack thermal ledger (#43)",
        "## App 1: grid_phasor_monitor (#45)",
        "## App 3: infra_vibration_anomaly (#48)",
        "## App 3 on `digits_cnn1d_qdq.onnx` (#48, #951)",
        "## App 3 on `digits_cnn2d_qdq.onnx` (#48, #951)",
    ];
    assert_eq!(secs.len(), heads.len());
    assert_eq!(ONNX_MODELS.len(), 2);
    let mut at = 0;
    for (s, head) in secs.iter().zip(heads) {
        assert!(s.markdown.starts_with(head), "{head}");
        let i = md[at..].find(s.markdown.trim_end()).expect(head);
        at += i;
        for p in &prices {
            let label = p.label();
            assert!(label.starts_with("UNCALIBRATED ("), "{label}");
            assert!(s.markdown.contains(&label), "{head}: {label}");
        }
        assert!(s.markdown.contains("[I]"), "{head}");
        assert!(s.ledger_rows > 0, "{head}");
        let index = format!(
            "| {} | {} | `{}` | {} | {} | {} | {} | {} |",
            s.app,
            s.issue,
            s.module,
            s.unit,
            s.ledger_rows,
            s.tank_rows,
            s.markdown.matches("UNCALIBRATED").count(),
            s.markdown.matches("[I]").count()
        );
        assert!(md.contains(&index), "{index}");
    }
    let [orbital, stack, grid, vib, cnn1d, cnn2d] = &secs[..] else {
        panic!("six sections");
    };
    assert!(orbital.markdown.contains("`assume radiator-areal-density`"));
    assert!(stack.markdown.contains("`assume stack-thermal-limit`"));
    assert!(grid.markdown.contains("Harmonic detector: not measured"));
    assert!(grid.markdown.contains("LOWER BOUND") && grid.markdown.contains("UPPER BOUND"));
    assert!(
        vib.markdown
            .contains(&format!("Not priced: {QCNN_NOT_PRICED}"))
    );
    for s in [cnn1d, cnn2d] {
        assert!(
            s.markdown
                .contains(&format!("Not priced: {ONNX_NOT_PRICED}"))
        );
    }
    for s in [vib, cnn1d, cnn2d] {
        assert!(s.markdown.contains("not priced [I]"), "{}", s.app);
        assert!(
            s.markdown.contains("one inference at 1 Hz [I]"),
            "{}",
            s.app
        );
    }
}

#[test]
fn model_md_is_unchanged_by_the_apps_report() {
    assert_eq!(report::render().expect("MODEL.md"), MODEL_MD);
    assert!(!MODEL_MD.contains("## App "));
}
