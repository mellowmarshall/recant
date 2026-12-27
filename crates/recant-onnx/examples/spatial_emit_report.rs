//! Write standalone programs and live parity evidence to the supplied directory.

#[path = "../fixtures/baby_jev.rs"]
#[expect(dead_code, reason = "The two-classifier watcher is a separate example")]
mod baby_jev;
#[path = "../fixtures/transformer.rs"]
mod transformer;

use recant_mir::spatial::LinkKind;
use recant_onnx::parse_tcn::parse_tcn_onnx;
use recant_onnx::spatial_emit::report::{Case, json, markdown};
use recant_onnx::spatial_emit::{Config, emit_tcn, emit_transformer};
use recant_onnx::spatial_map::Mapping;
use recant_onnx::tcn_proto::encode_tcn_onnx;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("expected an output directory")?,
    );
    fs::create_dir_all(&dir)?;
    let fixture = baby_jev::baby_jev_spec();
    let spec = parse_tcn_onnx(
        &encode_tcn_onnx(&fixture)?,
        fixture.name,
        fixture.class_labels,
    )?;
    let net = transformer::stack(2, 2);
    let inputs = [
        transformer::INPUT.to_vec(),
        vec![0; 16],
        vec![-128; 16],
        vec![127; 16],
        vec![
            40, -60, 90, -110, 120, -25, 75, -95, -30, 55, 20, -80, -40, 115, 75, 10,
        ],
        (0..16).map(|i| (i * 71 + 13) % 256 - 128).collect(),
    ];
    let mut cases = Vec::new();
    for link in LinkKind::ALL {
        let mapping = Mapping {
            link,
            ..Mapping::default()
        };
        for capacity in [1, 2, 4] {
            for commit in [false, true] {
                let config = Config {
                    mapping,
                    capacity,
                    commit,
                };
                let mode = if commit { "commit" } else { "reversible" };
                for (name, p) in [
                    ("baby_jev", emit_tcn(&spec, config)?),
                    ("rev_transformer", emit_transformer(&net, config)?),
                ] {
                    let file = format!("{name}_{}_n{capacity}_{mode}.rc", link.name());
                    cases.push(Case::run(&p, &file, &inputs)?);
                    fs::write(dir.join(file), p.source())?;
                }
            }
        }
    }
    fs::write(dir.join("spatial_emit.json"), json(&cases))?;
    fs::write(dir.join("spatial_emit.md"), markdown(&cases))?;
    Ok(())
}
