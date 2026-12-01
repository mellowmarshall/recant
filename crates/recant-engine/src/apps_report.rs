//! Renders spec/engine/APPS.md, the Track 5 engine applications: App A
//! ([`crate::apps_orbital`], #42), App B ([`crate::apps_stack3d`], #43),
//! App 1 ([`crate::apps_grid`], #45), App 3 on `qcnn`
//! ([`crate::apps_vib`], #48 slice 1) and App 3 on the committed ONNX
//! CNNs ([`crate::apps_vib_onnx`], #951) and residual CNN
//! ([`ONNX_RESIDUAL`], #986), each section its module's own
//! markdown from live runs of the report kernels ([`crate::cases::all`])
//! and the committed tables. The ONNX inferences run [`ONNX_ROW`] of each
//! model's ORT record (the ledger is the same on every row).

use std::fmt::Write;
use std::thread::{self, ScopedJoinHandle};

use crate::apps_vib::Inference;
use crate::apps_vib_onnx::{self, OnnxModel, ort_records};
use crate::cases::{self, Case};
use crate::prices::{Prices, Tables};
use crate::{apps_grid, apps_grid_harmonic, apps_orbital, apps_stack3d, apps_vib};

const HEADER: &str =
    "<!-- GENERATED from crates/recant-engine by recant-engine-report --apps; do not edit -->\n";

/// The ORT record row each ONNX inference runs.
pub const ONNX_ROW: usize = 0;

/// The committed ONNX CNNs of App 3 slice 2: (file, model, ORT record).
pub const ONNX_MODELS: [(&str, &[u8], &str); 2] = [
    (
        "digits_cnn1d_qdq.onnx",
        include_bytes!("../../recant-onnx/data/digits_cnn1d_qdq.onnx"),
        include_str!("../../recant-onnx/data/digits_cnn1d_qdq_ort.tsv"),
    ),
    (
        "digits_cnn2d_qdq.onnx",
        include_bytes!("../../recant-onnx/data/digits_cnn2d_qdq.onnx"),
        include_str!("../../recant-onnx/data/digits_cnn2d_qdq_ort.tsv"),
    ),
];

/// The committed residual ONNX CNN of App 3 slice 3 (#986): (file, model,
/// ORT record). Its own entry, not in [`ONNX_MODELS`], which App 4's
/// battery ledger also runs.
pub const ONNX_RESIDUAL: (&str, &[u8], &str) = (
    "digits_resnet1d_qdq.onnx",
    include_bytes!("../../recant-onnx/data/digits_resnet1d_qdq.onnx"),
    include_str!("../../recant-onnx/data/digits_resnet1d_qdq_ort.tsv"),
);

/// One rendered app section with its index entry.
pub struct Section {
    /// The app's name in the index.
    pub app: String,
    /// The issue it advances.
    pub issue: &'static str,
    /// The module that renders it.
    pub module: &'static str,
    /// What one priced unit of work is.
    pub unit: &'static str,
    /// The ledger rows.
    pub ledger_rows: usize,
    /// The continuous vs burst tank rows (0 where the app has none).
    pub tank_rows: usize,
    /// The section's markdown.
    pub markdown: String,
}

fn onnx_section(
    name: &str,
    bytes: &[u8],
    tsv: &str,
    cs: &[Case],
    p: &[Prices],
) -> Result<Section, String> {
    let m = OnnxModel::new(bytes).map_err(|e| format!("{name}: {e}"))?;
    let recs = ort_records(tsv).map_err(|e| format!("{name}: {e}"))?;
    let r = recs
        .get(ONNX_ROW)
        .ok_or(format!("{name}: no ORT row {ONNX_ROW}"))?;
    let (xq, ort) =
        r.q.split_first()
            .ok_or(format!("{name}: an empty ORT row"))?;
    let inf = m.infer(cs, xq, ort).map_err(|e| format!("{name}: {e}"))?;
    let rows = apps_vib_onnx::rows(&inf, p)?;
    let tank = apps_vib_onnx::tank(&inf, p)?;
    Ok(Section {
        app: format!("App 3 on `{name}`"),
        issue: "#48, #951",
        module: "apps_vib_onnx",
        unit: "one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs)",
        ledger_rows: rows.len(),
        tank_rows: tank.len(),
        markdown: apps_vib_onnx::markdown(name, &m, &inf, &rows, &tank),
    })
}

fn join<T>(h: ScopedJoinHandle<'_, Result<T, String>>) -> Result<T, String> {
    h.join()
        .unwrap_or_else(|_| Err("an app section panicked".into()))
}

/// Every app section at the price sets `p` of tables `t`, in APPS.md
/// order, or why one cannot be rendered: a report kernel or an ONNX stage
/// that is not bit-exact, a run that does not reverse, a missing row.
pub fn sections(t: &Tables, p: &[Prices]) -> Result<Vec<Section>, String> {
    let cs = cases::all().map_err(|e| format!("{e:?}"))?;
    if let Some(c) = cs.iter().find(|c| !c.matches_golden) {
        return Err(format!("{} differs from its golden output", c.name));
    }
    let cs = &cs;
    let (stack, onnx, rest) = thread::scope(|sc| {
        let stack = sc.spawn(recant_meter::carry(|| apps_stack3d::rows(cs, p)));
        let onnx: Vec<_> = ONNX_MODELS
            .into_iter()
            .chain([ONNX_RESIDUAL])
            .map(|(name, bytes, tsv)| {
                sc.spawn(recant_meter::carry(move || {
                    onnx_section(name, bytes, tsv, cs, p)
                }))
            })
            .collect();
        let rest = (|| -> Result<_, String> {
            let inf = Inference::run(cs)?;
            Ok((
                apps_orbital::rows(t, cs, p)?,
                (
                    apps_grid::rows(cs, p)?,
                    apps_grid::tank(cs, p)?,
                    apps_grid_harmonic::verdicts()?,
                ),
                (apps_vib::rows(&inf, p)?, apps_vib::tank(&inf, p)?),
                inf,
            ))
        })();
        let onnx: Vec<_> = onnx.into_iter().map(join).collect();
        (join(stack), onnx, rest)
    });
    let (stack, (orbital, (grid, grid_tank, verdicts), (vib, vib_tank), inf)) = (stack?, rest?);
    let mut out = vec![
        Section {
            app: "App A: orbital compute ledger".into(),
            issue: "#42",
            module: "apps_orbital",
            unit: "one run of each report kernel",
            ledger_rows: orbital.len(),
            tank_rows: 0,
            markdown: apps_orbital::markdown(&orbital),
        },
        Section {
            app: "App B: 3D-stack thermal ledger".into(),
            issue: "#43",
            module: "apps_stack3d",
            unit: "one report kernel per tier",
            ledger_rows: stack.len(),
            tank_rows: 0,
            markdown: apps_stack3d::markdown(&stack),
        },
        Section {
            app: "App 1: grid_phasor_monitor".into(),
            issue: "#45",
            module: "apps_grid",
            unit: "one grid cycle (Q15 FFT + harmonic detector + ChaCha20 + CRC-32)",
            ledger_rows: grid.len(),
            tank_rows: grid_tank.len(),
            markdown: apps_grid::markdown(&grid, &grid_tank, &verdicts),
        },
        Section {
            app: "App 3: infra_vibration_anomaly (`qcnn`)".into(),
            issue: "#48",
            module: "apps_vib",
            unit: "one inference (Q15 FIR + the qcnn GEMM tiles and max-pooling runs)",
            ledger_rows: vib.len(),
            tank_rows: vib_tank.len(),
            markdown: apps_vib::markdown(&inf, &vib, &vib_tank),
        },
    ];
    for s in onnx {
        out.push(s?);
    }
    Ok(out)
}

/// APPS.md, or why it cannot be rendered (see [`sections`]).
pub fn render() -> Result<String, String> {
    let t = Tables::committed()?;
    let prices = Prices::all(&t)?;
    Ok(markdown(&prices, &sections(&t, &prices)?))
}

/// APPS.md of the sections `secs` at the price sets `prices`: the header,
/// the sets' labels, the index, then every section.
pub fn markdown(prices: &[Prices], secs: &[Section]) -> String {
    let mut s = String::from(HEADER);
    let _ = writeln!(
        s,
        "# Engine applications (Track 5): generated numbers\n\nThe engine applications of `crates/recant-engine`, each section rendered from live runs of the report kernels (every result equal to its golden function), the ONNX CNNs (bit-exact with ONNX Runtime's record, row {ONNX_ROW}) and the committed tables. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale. Every energy carries its price set's label: CALIBRATED where #23's gate is closed at the set's pick (`stage2-10MHz`), UNCALIBRATED where it is open (`stage2-1MHz`); a CALIBRATED set keeps every [I] input, each set's listed below; [I] marks an input or assumption, `not priced [I]` work outside the ledger.\n\nPrice sets:\n"
    );
    for p in prices {
        let _ = writeln!(
            s,
            "- `{}`: {}; [I]: {}",
            p.name,
            p.label(),
            p.assumed().join(", ")
        );
    }
    let _ = writeln!(
        s,
        "\n## Index\n\n| App | Issue | Module | Unit of work | Ledger rows | Tank rows | CALIBRATED labels | UNCALIBRATED labels | [I] marks |\n|---|---|---|---|---|---|---|---|---|"
    );
    for x in secs {
        let uncal = x.markdown.matches("UNCALIBRATED").count();
        let _ = writeln!(
            s,
            "| {} | {} | `{}` | {} | {} | {} | {} | {} | {} |",
            x.app,
            x.issue,
            x.module,
            x.unit,
            x.ledger_rows,
            x.tank_rows,
            x.markdown.matches("CALIBRATED").count() - uncal,
            uncal,
            x.markdown.matches("[I]").count()
        );
    }
    for x in secs {
        let _ = write!(s, "\n{}", x.markdown.trim_end());
        s.push('\n');
    }
    s
}
