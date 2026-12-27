#![doc = "Write six Edition 2028 comparisons and two topology skeletons to the supplied directory."]

#[path = "../fixtures/baby_jev.rs"]
mod baby_jev;
#[path = "../fixtures/transformer.rs"]
mod transformer;

use recant_onnx::spatial_map::render::{comparison_json, comparison_markdown};
use recant_onnx::spatial_map::{Mapping, SpatialAiPlan};
use recant_onnx::tcn_parked::ParkedWeightConfig::{PerWeight, SharedValues};
use recant_onnx::transformer_parked::TransformerParkPolicy::{PerLayer, SharedBank};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("expected an output directory")?,
    );
    let mapping = Mapping::default();
    let spec = baby_jev::baby_jev_spec();
    let shared = SpatialAiPlan::for_tcn(&spec, SharedValues, mapping)?;
    let single = SpatialAiPlan::for_transformer(
        &transformer::stack(1, 2),
        SharedBank,
        &transformer::INPUT,
        mapping,
    )?;
    let mut reports = vec![
        shared.roofline()?,
        SpatialAiPlan::for_tcn(&spec, PerWeight, mapping)?.roofline()?,
        SpatialAiPlan::for_watcher(&baby_jev::watcher(), SharedValues, mapping)?.roofline()?,
        single.roofline()?,
    ];
    for (layers, heads, policy) in [(2, 2, PerLayer), (1, 4, SharedBank)] {
        let net = transformer::stack(layers, heads);
        reports.push(
            SpatialAiPlan::for_transformer(&net, policy, &transformer::INPUT, mapping)?
                .roofline()?,
        );
    }
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("baby_jev_ed2028.rc"), shared.source())?;
    fs::write(dir.join("rev_transformer_ed2028.rc"), single.source())?;
    fs::write(dir.join("spatial_ai.json"), comparison_json(&reports))?;
    fs::write(dir.join("spatial_ai.md"), comparison_markdown(&reports))?;
    Ok(())
}
