//! The shared ONNX inputs for the partition report and executable tests.

#[path = "baby_jev.rs"]
#[expect(dead_code, reason = "Only the dilated classifier is used here")]
mod baby_jev;
#[path = "transformer.rs"]
mod transformer;

use self::transformer::INPUT;
use recant_onnx::spatial_partition::{Network, encode_mixer_onnx};
pub const RESNET: &[u8] = include_bytes!("../data/digits_resnet1d_qdq.onnx");

pub fn mixer() -> Vec<u8> {
    encode_mixer_onnx(
        2,
        4,
        [&[3, -2, 1, 4], &[2, 1, -3, 2]],
        [
            &[2, 0, 1, 0, 1, 2, 0, -2, 0, -1, 4, 2, 1, 0, -1, 2],
            &[1, 2, -1, 4, 2, 0, 1, -1, -2, 3, 0, 2, 0, 1, -3, 2],
        ],
    )
    .unwrap()
}

pub fn residual_row() -> (Vec<i32>, Vec<i32>) {
    let row = include_str!("../data/digits_resnet1d_qdq_ort.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .nth(1)
        .unwrap();
    let cols: Vec<_> = row.split('\t').collect();
    let read = |s: &str| s.split(',').map(|v| v.parse().unwrap()).collect();
    (read(cols[4]), read(cols[9]))
}

pub fn each(
    mut f: impl FnMut(&str, &Network<'_>, &[i32]) -> Result<(), String>,
) -> Result<(), String> {
    let spec = baby_jev::baby_jev_spec();
    let bytes = recant_onnx::tcn_proto::encode_tcn_onnx(&spec).map_err(|e| e.to_string())?;
    let tcn = recant_onnx::parse_tcn::parse_tcn_onnx(&bytes, spec.name, spec.class_labels)
        .map_err(|e| e.to_string())?;
    f("baby_jev", &Network::tcn(&tcn, &INPUT)?, &INPUT)?;
    let stack = transformer::stack(2, 2);
    f(
        "rev_transformer",
        &Network::transformer(&stack, &INPUT)?,
        &INPUT,
    )?;
    let (x, _) = residual_row();
    f("conv_residual", &Network::qdq(RESNET, &x)?, &x)?;
    let m = &INPUT[..8];
    f("mlp_mixer", &Network::qdq(&mixer(), m)?, m)
}
