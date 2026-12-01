//! spec/engine/APPS.md (#963): the committed file is the live render of
//! every Track 5 app section byte for byte, each section carries its
//! sets' labels (CALIBRATED at 10 MHz, UNCALIBRATED at 1 MHz) and its [I]
//! disclosures, the index counts its rows,
//! and MODEL.md is still the live render of `report::render`.

use recant_engine::apps_report::{self, ONNX_MODELS, ONNX_RESIDUAL};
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
        "## App 3 on `digits_resnet1d_qdq.onnx` (#48, #951)",
    ];
    assert_eq!(secs.len(), heads.len());
    assert_eq!(
        ONNX_MODELS.len(),
        2,
        "App 4's battery ledger runs these two"
    );
    assert_eq!(ONNX_RESIDUAL.0, "digits_resnet1d_qdq.onnx");
    let mut at = 0;
    for (s, head) in secs.iter().zip(heads) {
        assert!(s.markdown.starts_with(head), "{head}");
        let i = md[at..].find(s.markdown.trim_end()).expect(head);
        at += i;
        for p in &prices {
            let label = p.label();
            assert_eq!(label, crate::want_label(&p.name), "{label}");
            assert!(s.markdown.contains(&label), "{head}: {label}");
        }
        assert!(s.markdown.contains("[I]"), "{head}");
        assert!(s.ledger_rows > 0, "{head}");
        let index = format!(
            "| {} | {} | `{}` | {} | {} | {} | {} | {} | {} |",
            s.app,
            s.issue,
            s.module,
            s.unit,
            s.ledger_rows,
            s.tank_rows,
            s.markdown.matches("CALIBRATED").count() - s.markdown.matches("UNCALIBRATED").count(),
            s.markdown.matches("UNCALIBRATED").count(),
            s.markdown.matches("[I]").count()
        );
        assert!(md.contains(&index), "{index}");
    }
    let [orbital, stack, grid, vib, cnn1d, cnn2d, resnet] = &secs[..] else {
        panic!("seven sections");
    };
    assert!(orbital.markdown.contains("`assume radiator-areal-density`"));
    assert!(stack.markdown.contains("`assume stack-thermal-limit`"));
    assert!(
        grid.markdown
            .contains("Harmonic detector: IEEE 519-2014 Table 1")
    );
    assert!(
        grid.markdown
            .contains("so every ratio is conservative against the array [I]")
    );
    assert!(!grid.markdown.contains("not measured"));
    assert!(grid.markdown.contains("LOWER BOUND") && grid.markdown.contains("UPPER BOUND"));
    assert!(
        vib.markdown
            .contains(&format!("Not priced: {QCNN_NOT_PRICED}"))
    );
    for what in [
        "every pool or Add run",
        "the skip value held off the array",
        "Flatten (a reading order) not priced [I]",
        "each stage the stage table marks controller-side",
    ] {
        assert!(ONNX_NOT_PRICED.contains(what), "{what}");
    }
    assert!(vib.markdown.contains("+ 18 max-pooling runs (pool1, pool2"));
    for s in [cnn1d, cnn2d] {
        assert!(s.markdown.contains("| 1 | MaxPool | 64 | 4 |"), "{}", s.app);
    }
    assert!(resnet.markdown.contains("| 2 | Add | 128 | 8 |"));
    assert!(
        resnet
            .markdown
            .contains("| 3 | AvgPool | 64 | 0 | no: controller-side")
    );
    for s in [cnn1d, cnn2d, resnet] {
        assert!(
            s.markdown
                .contains(&format!("Not priced: {ONNX_NOT_PRICED}"))
        );
    }
    assert!(
        resnet
            .markdown
            .contains("Q15 FIR + 35 GEMM tiles + 8 pool and Add runs of the ONNX model")
    );
    assert_eq!((resnet.ledger_rows, resnet.tank_rows), (12, 4));
    for s in [vib, cnn1d, cnn2d, resnet] {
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
