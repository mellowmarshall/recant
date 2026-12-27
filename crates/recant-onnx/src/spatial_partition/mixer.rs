use crate::graph::QParams;
use crate::tcn_proto::{GraphBuilder, encode_value_info, tensor_f32, tensor_i8};
use crate::tensor::FLOAT;

/// Serialize a token-major, two-axis residual MLP-Mixer block. Each axis
/// uses two shared square [input, output] int8 matrices at scale 1/4.
/// The hidden zero point folds ReLU into QLinearMatMul saturation.
pub fn encode_mixer_onnx(
    tokens: usize,
    channels: usize,
    token: [&[i8]; 2],
    channel: [&[i8]; 2],
) -> Result<Vec<u8>, String> {
    let n = tokens.checked_mul(channels).ok_or("mixer shape overflow")?;
    let tables = 2 * crate::residual::TABLE + 4 * crate::requant::STEPS;
    let per_matrix = (crate::emit::MAX_ROM_WORDS - tables) / 4;
    if n == 0 || n.saturating_mul(n.saturating_add(1)) > per_matrix {
        return Err("invalid mixer shape".into());
    }
    let mut g = GraphBuilder::new();
    let q = QParams {
        scale: 0.25,
        zero: 0,
    };
    g.qdq("input", "x", "input_q", q, true);
    g.inits.push(tensor_f32("scale", &[], &[q.scale]));
    g.inits.push(tensor_i8("zero", &[], &[0]));
    g.inits.push(tensor_i8("relu", &[], &[-128]));
    let dims = [n as i64, n as i64];
    let mut cur = "input_q".to_string();
    for (axis, (width, stride, layers)) in [(tokens, channels, token), (channels, 1, channel)]
        .into_iter()
        .enumerate()
    {
        let skip = cur.clone();
        for (l, weights) in layers.into_iter().enumerate() {
            if weights.len() != width * width {
                return Err("invalid mixer projection".into());
            }
            let mut matrix = vec![0; n * n];
            for i in 0..n {
                let row = i / stride % width;
                for j in 0..width {
                    let col = i - row * stride + j * stride;
                    matrix[i * n + col] = weights[row * width + j];
                }
            }
            let name = format!("w{axis}_{l}");
            let out = format!("p{axis}_{l}");
            g.inits.push(tensor_i8(&name, &dims, &matrix));
            let (a, b) = if l == 0 {
                ("zero", "relu")
            } else {
                ("relu", "zero")
            };
            g.node(
                "QLinearMatMul",
                &out,
                &[&cur, "scale", a, &name, "scale", "zero", "scale", b],
                &[&out],
                &[],
            );
            cur = out;
        }
        let main = format!("branch{axis}");
        let side = format!("skip{axis}");
        let add = format!("add{axis}");
        g.qdq(&format!("dq{axis}"), &cur, &main, q, false);
        g.qdq(&format!("res{axis}"), &skip, &side, q, false);
        g.node("Add", &add, &[&main, &side], &[&add], &[]);
        cur = format!("result{axis}");
        g.qdq(&format!("q{axis}"), &add, &cur, q, true);
    }
    g.qdq("output", &cur, "y", q, false);
    let shape = [1, n as i64];
    Ok(g.finish(
        encode_value_info("x", FLOAT, &shape),
        encode_value_info("y", FLOAT, &shape),
    ))
}
