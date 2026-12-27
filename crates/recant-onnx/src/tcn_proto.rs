//! Canonical ONNX protobuf serializer for quantized causal dilated 1D TCN
//! stream classifiers (`ai.onnx` opset 13).

use crate::graph::QParams;
use crate::tcn::{
    TcnError, TcnHeadRequant, TcnLayer, TcnPoolKind, TcnPoolRequant, TcnRequant, TcnStreamSpec,
};
use crate::tensor::{FLOAT, INT8, INT32, INT64};

fn push_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn push_bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    push_varint(out, u64::from((field << 3) | 2));
    push_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn push_str(out: &mut Vec<u8>, field: u32, s: &str) {
    push_bytes(out, field, s.as_bytes());
}

fn push_u64(out: &mut Vec<u8>, field: u32, v: u64) {
    push_varint(out, u64::from(field << 3));
    push_varint(out, v);
}

pub(crate) fn encode_value_info(name: &str, elem: i32, dims: &[i64]) -> Vec<u8> {
    let mut shape = Vec::new();
    for &d in dims {
        let mut dim = Vec::new();
        push_u64(&mut dim, 1, d as u64);
        push_bytes(&mut shape, 1, &dim);
    }
    let mut tensor_ty = Vec::new();
    push_u64(&mut tensor_ty, 1, elem as u64);
    push_bytes(&mut tensor_ty, 2, &shape);
    let mut ty = Vec::new();
    push_bytes(&mut ty, 1, &tensor_ty);
    let mut info = Vec::new();
    push_str(&mut info, 1, name);
    push_bytes(&mut info, 2, &ty);
    info
}

fn encode_tensor_raw(name: &str, dtype: i32, dims: &[i64], raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &d in dims {
        push_u64(&mut out, 1, d as u64);
    }
    push_u64(&mut out, 2, dtype as u64);
    push_str(&mut out, 8, name);
    push_bytes(&mut out, 9, raw);
    out
}

pub(crate) fn tensor_f32(name: &str, dims: &[i64], vals: &[f32]) -> Vec<u8> {
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    encode_tensor_raw(name, FLOAT, dims, &raw)
}

pub(crate) fn tensor_i8(name: &str, dims: &[i64], vals: &[i8]) -> Vec<u8> {
    let raw: Vec<u8> = vals.iter().map(|&v| v as u8).collect();
    encode_tensor_raw(name, INT8, dims, &raw)
}

fn tensor_i32(name: &str, dims: &[i64], vals: &[i32]) -> Vec<u8> {
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    encode_tensor_raw(name, INT32, dims, &raw)
}

fn tensor_i64(name: &str, dims: &[i64], vals: &[i64]) -> Vec<u8> {
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    encode_tensor_raw(name, INT64, dims, &raw)
}

fn attr_i(name: &str, v: i64) -> Vec<u8> {
    let mut out = Vec::new();
    push_str(&mut out, 1, name);
    push_u64(&mut out, 3, v as u64);
    push_u64(&mut out, 20, 2);
    out
}

fn attr_f(name: &str, v: f32) -> Vec<u8> {
    let mut out = Vec::new();
    push_str(&mut out, 1, name);
    push_varint(&mut out, u64::from((2u32 << 3) | 5));
    out.extend_from_slice(&v.to_le_bytes());
    push_u64(&mut out, 20, 1);
    out
}

pub(crate) fn attr_ints(name: &str, vals: &[i64]) -> Vec<u8> {
    let mut packed = Vec::new();
    for &v in vals {
        push_varint(&mut packed, v as u64);
    }
    let mut out = Vec::new();
    push_str(&mut out, 1, name);
    push_bytes(&mut out, 8, &packed);
    push_u64(&mut out, 20, 7);
    out
}

pub(crate) struct GraphBuilder {
    nodes: Vec<Vec<u8>>,
    pub(crate) inits: Vec<Vec<u8>>,
}

impl GraphBuilder {
    pub(crate) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            inits: Vec::new(),
        }
    }

    pub(crate) fn node(
        &mut self,
        op: &str,
        name: &str,
        ins: &[&str],
        outs: &[&str],
        attrs: &[Vec<u8>],
    ) {
        let mut out = Vec::new();
        for i in ins {
            push_str(&mut out, 1, i);
        }
        for o in outs {
            push_str(&mut out, 2, o);
        }
        push_str(&mut out, 3, name);
        push_str(&mut out, 4, op);
        for a in attrs {
            push_bytes(&mut out, 5, a);
        }
        self.nodes.push(out);
    }

    pub(crate) fn qdq(&mut self, prefix: &str, src: &str, dst: &str, qp: QParams, quantize: bool) {
        let s = format!("{prefix}_scale");
        let z = format!("{prefix}_zp");
        self.inits.push(tensor_f32(&s, &[], &[qp.scale]));
        self.inits.push(tensor_i8(&z, &[], &[qp.zero as i8]));
        let op = if quantize {
            "QuantizeLinear"
        } else {
            "DequantizeLinear"
        };
        self.node(op, prefix, &[src, &s, &z], &[dst], &[]);
    }

    fn bias_dq(&mut self, prefix: &str, biases: &[i32], scale: f32) -> String {
        let b = format!("{prefix}_b");
        let s = format!("{prefix}_b_scale");
        let z = format!("{prefix}_b_zp");
        let out = format!("{prefix}_b_dq");
        self.inits
            .push(tensor_i32(&b, &[biases.len() as i64], biases));
        self.inits.push(tensor_f32(&s, &[], &[scale]));
        self.inits.push(tensor_i32(&z, &[], &[0]));
        self.node(
            "DequantizeLinear",
            &format!("{prefix}_dq_b"),
            &[&b, &s, &z],
            &[&out],
            &[],
        );
        out
    }

    fn encode_layer(
        &mut self,
        idx: usize,
        layer: &TcnLayer,
        cur: &str,
    ) -> Result<String, TcnError> {
        let TcnRequant::StepTable {
            input,
            weight,
            output,
        } = layer.requant
        else {
            return Err(TcnError::UnsupportedOnnx {
                why: format!("layer {idx}: fixed-shift requantization is unsupported in ONNX"),
            });
        };
        let p = format!("l{idx}");
        let (x_dq, w, w_dq) = (format!("{p}_x_dq"), format!("{p}_w"), format!("{p}_w_dq"));
        self.qdq(&format!("{p}_dq_x"), cur, &x_dq, input, false);
        let w_dims = [
            layer.out_channels as i64,
            layer.in_channels as i64,
            layer.kernel_size as i64,
        ];
        self.inits.push(tensor_i8(&w, &w_dims, &layer.weights));
        self.qdq(&format!("{p}_dq_w"), &w, &w_dq, weight, false);
        let b_dq = self.bias_dq(&p, &layer.biases, input.scale * weight.scale);
        let conv_out = format!("{p}_conv");
        let attrs = [
            attr_ints("dilations", &[layer.dilation as i64]),
            attr_ints("pads", &[layer.pad_left as i64, layer.pad_right as i64]),
            attr_ints("strides", &[1]),
            attr_i("group", 1),
            attr_ints("kernel_shape", &[layer.kernel_size as i64]),
        ];
        self.node(
            "Conv",
            &conv_out,
            &[&x_dq, &w_dq, &b_dq],
            &[&conv_out],
            &attrs,
        );
        let post = if layer.relu {
            let relu_out = format!("{p}_relu");
            self.node("Relu", &relu_out, &[&conv_out], &[&relu_out], &[]);
            relu_out
        } else {
            conv_out
        };
        let conv_q = format!("{p}_q");
        self.qdq(&format!("{p}_quant"), &post, &conv_q, output, true);
        if !layer.residual {
            return Ok(conv_q);
        }
        let skip_dq = format!("{p}_skip_dq");
        let main_dq = format!("{p}_main_dq");
        let add_out = format!("{p}_add");
        let res_q = format!("{p}_res_q");
        self.qdq(&format!("{p}_dq_skip"), cur, &skip_dq, input, false);
        self.qdq(&format!("{p}_dq_main"), &conv_q, &main_dq, output, false);
        self.node(
            "Add",
            &format!("{p}_res_add"),
            &[&main_dq, &skip_dq],
            &[&add_out],
            &[],
        );
        self.qdq(&format!("{p}_res_quant"), &add_out, &res_q, output, true);
        Ok(res_q)
    }

    pub(crate) fn finish(self, x_info: Vec<u8>, y_info: Vec<u8>) -> Vec<u8> {
        let mut graph = Vec::new();
        for n in &self.nodes {
            push_bytes(&mut graph, 1, n);
        }
        for t in &self.inits {
            push_bytes(&mut graph, 5, t);
        }
        push_bytes(&mut graph, 11, &x_info);
        push_bytes(&mut graph, 12, &y_info);
        let mut opset = Vec::new();
        push_str(&mut opset, 1, "");
        push_u64(&mut opset, 2, 13);
        let mut model = Vec::new();
        push_u64(&mut model, 1, 8);
        push_bytes(&mut model, 7, &graph);
        push_bytes(&mut model, 8, &opset);
        model
    }
}

/// Encode a QDQ [`TcnStreamSpec`] into a canonical ONNX `ModelProto` byte buffer
/// (opset 13) ending in `ArgMax` (`select_last_index = 0`).
pub fn encode_tcn_onnx(spec: &TcnStreamSpec) -> Result<Vec<u8>, TcnError> {
    spec.validate()?;
    let first_in = match spec.layers[0].requant {
        TcnRequant::StepTable { input, .. } => input,
        TcnRequant::Shift { .. } => {
            return Err(TcnError::UnsupportedOnnx {
                why: "fixed-shift layer requantization has no exact ONNX QDQ representation".into(),
            });
        }
    };
    let TcnPoolRequant::QParams {
        input: pool_in,
        output: pool_out,
    } = spec.pool.requant
    else {
        return Err(TcnError::UnsupportedOnnx {
            why: "fixed-shift pool requantization has no exact ONNX QDQ representation".into(),
        });
    };
    let TcnHeadRequant::StepTable {
        input: head_in,
        weight: head_w,
        output: head_out,
    } = spec.head.requant
    else {
        return Err(TcnError::UnsupportedOnnx {
            why: "ONNX serialization requires StepTable head requantization".into(),
        });
    };
    let mut gb = GraphBuilder::new();
    let mut cur = "x_q".to_string();
    gb.qdq("in_q", "x", &cur, first_in, true);
    for (idx, layer) in spec.layers.iter().enumerate() {
        cur = gb.encode_layer(idx, layer, &cur)?;
    }
    gb.qdq("pool_dq", &cur, "pool_x_dq", pool_in, false);
    match spec.pool.kind {
        TcnPoolKind::GlobalAvg => {
            gb.node(
                "GlobalAveragePool",
                "tcn_pool",
                &["pool_x_dq"],
                &["pool_f"],
                &[],
            );
        }
        TcnPoolKind::GlobalSum => {
            gb.inits.push(tensor_i64("pool_axes", &[1], &[2]));
            gb.node(
                "ReduceSum",
                "tcn_pool",
                &["pool_x_dq", "pool_axes"],
                &["pool_f"],
                &[attr_i("keepdims", 1)],
            );
        }
    }
    gb.qdq("pool_q", "pool_f", "pool_q", pool_out, true);
    gb.node(
        "Flatten",
        "pool_flatten",
        &["pool_q"],
        &["pool_flat"],
        &[attr_i("axis", 1)],
    );
    gb.qdq("head_dq_x", "pool_flat", "head_x_dq", head_in, false);
    let hw_dims = [spec.head.num_classes as i64, spec.head.in_channels as i64];
    gb.inits
        .push(tensor_i8("head_w", &hw_dims, &spec.head.weights));
    gb.qdq("head_dq_w", "head_w", "head_w_dq", head_w, false);
    let head_b_dq = gb.bias_dq("head", &spec.head.biases, head_in.scale * head_w.scale);
    gb.node(
        "Gemm",
        "head_gemm",
        &["head_x_dq", "head_w_dq", &head_b_dq],
        &["head_logits_f"],
        &[
            attr_i("transB", 1),
            attr_f("alpha", 1.0),
            attr_f("beta", 1.0),
        ],
    );
    gb.qdq("head_q", "head_logits_f", "head_logits_q", head_out, true);
    gb.node(
        "ArgMax",
        "head_argmax",
        &["head_logits_q"],
        &["class_id"],
        &[
            attr_i("axis", 1),
            attr_i("keepdims", 0),
            attr_i("select_last_index", 0),
        ],
    );
    Ok(gb.finish(
        encode_value_info(
            "x",
            FLOAT,
            &[1, spec.in_channels as i64, spec.window_len as i64],
        ),
        encode_value_info("class_id", INT64, &[1]),
    ))
}
