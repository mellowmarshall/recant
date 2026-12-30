#![doc = "End-to-end ONNX RevAttention & RevTransformerBlock -> .rc -> R4LAL-2W -> GF180MCU GDSII + SPICE + A-STA tests."]

use std::path::PathBuf;
use std::process::Command;

use recant_layout::r4lal::compile::{SiliconBuild, compile_onnx};
use recant_layout::r4lal::library::CellLibrary;
use recant_layout::r4lal::signoff::SignoffSetup;
use recant_netlist::asta_char::{ProcessCorner, TechNode};
use recant_netlist::asta_report::asta_to_json;
use recant_netlist::asta_types::AstaConfig;
use recant_netlist::optical_synth::synthesize_module;
use recant_netlist::r4lal_lower::{lower_rc_source_r4lal, lower_rev_circuit_r4lal};
use recant_onnx::silicon::{
    SiliconLowering, SiliconOptions, SiliconOverflow, SiliconTarget, WeightRegime,
};
use recant_onnx::tensor::{BOOL, FLOAT, INT8, INT64};

#[derive(Clone)]
enum Raw {
    V(u64),
    B(Vec<u8>),
}

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn encode(fields: &[(u32, Raw)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (num, val) in fields {
        let wt = match val {
            Raw::V(_) => 0,
            Raw::B(_) => 2,
        };
        varint(((u64::from(*num)) << 3) | wt, &mut out);
        match val {
            Raw::V(v) => varint(*v, &mut out),
            Raw::B(b) => {
                varint(b.len() as u64, &mut out);
                out.extend_from_slice(b);
            }
        }
    }
    out
}

fn text(s: &str) -> Raw {
    Raw::B(s.as_bytes().to_vec())
}

fn value_info(name: &str, elem: i32, dims: &[i64]) -> Raw {
    let shape: Vec<(u32, Raw)> = dims
        .iter()
        .map(|&d| (1, Raw::B(encode(&[(1, Raw::V(d as u64))]))))
        .collect();
    let tt = Raw::B(encode(&[
        (1, Raw::V(elem as u64)),
        (2, Raw::B(encode(&shape))),
    ]));
    let ty = Raw::B(encode(&[(1, tt)]));
    Raw::B(encode(&[(1, text(name)), (2, ty)]))
}

fn tensor_f32(name: &str, dims: &[i64], vals: &[f32]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(FLOAT as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&f))
}

fn tensor_i8(name: &str, dims: &[i64], vals: &[i8]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(INT8 as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().map(|&v| v as u8).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&f))
}

fn tensor_i64(name: &str, dims: &[i64], vals: &[i64]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(INT64 as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&f))
}

fn tensor_bool(name: &str, dims: &[i64], vals: &[bool]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(BOOL as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().map(|&v| u8::from(v)).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&f))
}

fn attr_i(name: &str, v: i64) -> Raw {
    Raw::B(encode(&[
        (1, text(name)),
        (3, Raw::V(v as u64)),
        (20, Raw::V(2)),
    ]))
}

fn attr_ints(name: &str, vals: &[i64]) -> Raw {
    let mut b = Vec::new();
    for &v in vals {
        varint(v as u64, &mut b);
    }
    Raw::B(encode(&[(1, text(name)), (8, Raw::B(b)), (20, Raw::V(7))]))
}

fn node(op: &str, name: &str, ins: &[&str], outs: &[&str], attrs: Vec<Raw>) -> Raw {
    let mut f = Vec::new();
    for &i in ins {
        f.push((1, text(i)));
    }
    for &o in outs {
        f.push((2, text(o)));
    }
    f.push((3, text(name)));
    f.push((4, text(op)));
    for a in attrs {
        f.push((5, a));
    }
    Raw::B(encode(&f))
}

fn add_qdq(
    nodes: &mut Vec<Raw>,
    inits: &mut Vec<Raw>,
    prefix: &str,
    (src, dst): (&str, &str),
    (scale, zp): (f32, i8),
    quantize: bool,
) {
    inits.push(tensor_f32(&format!("{prefix}_s"), &[], &[scale]));
    inits.push(tensor_i8(&format!("{prefix}_z"), &[], &[zp]));
    let op = if quantize {
        "QuantizeLinear"
    } else {
        "DequantizeLinear"
    };
    nodes.push(node(
        op,
        prefix,
        &[src, &format!("{prefix}_s"), &format!("{prefix}_z")],
        &[dst],
        vec![],
    ));
}

#[allow(clippy::too_many_arguments)]
fn add_qdq_mm(
    nodes: &mut Vec<Raw>,
    inits: &mut Vec<Raw>,
    tag: &str,
    src_f: &str,
    dst_q: &str,
    k: usize,
    n: usize,
    w: &[i8],
    zp_out: i8,
    relu: bool,
) {
    let wq = format!("{tag}_wq");
    let wf = format!("{tag}_wf");
    let mm = format!("{tag}_mm");
    inits.push(tensor_i8(&wq, &[k as i64, n as i64], w));
    add_qdq(
        nodes,
        inits,
        &format!("{tag}_dqw"),
        (&wq, &wf),
        (1.0, 0),
        false,
    );
    nodes.push(node(
        "MatMul",
        &format!("{tag}_m"),
        &[src_f, &wf],
        &[&mm],
        vec![],
    ));
    let q_in = if relu {
        let r = format!("{tag}_r");
        nodes.push(node("Relu", &format!("{tag}_rn"), &[&mm], &[&r], vec![]));
        r
    } else {
        mm
    };
    add_qdq(
        nodes,
        inits,
        &format!("{tag}_qy"),
        (&q_in, dst_q),
        (1.0, zp_out),
        true,
    );
}

fn build_model(inputs: Vec<Raw>, outputs: Vec<Raw>, inits: Vec<Raw>, nodes: Vec<Raw>) -> Vec<u8> {
    let mut gf = Vec::new();
    for n in nodes {
        gf.push((1, n));
    }
    gf.push((2, text("recant_rev_attn_graph")));
    for t in inits {
        gf.push((5, t));
    }
    for i in inputs {
        gf.push((11, i));
    }
    for o in outputs {
        gf.push((12, o));
    }
    let opset = Raw::B(encode(&[(1, text("")), (2, Raw::V(14))]));
    encode(&[(1, Raw::V(8)), (7, Raw::B(encode(&gf))), (8, opset)])
}

#[allow(clippy::too_many_arguments)]
fn emit_causal_attn(
    nodes: &mut Vec<Raw>,
    inits: &mut Vec<Raw>,
    p: &str,
    src_q: &str,
    out_q: &str,
    d: usize,
    wq: &[i8],
    wk: &[i8],
    wv: &[i8],
    score_shift: u8,
    ctx_shift: u8,
) {
    let xf = format!("{p}_xf");
    add_qdq(
        nodes,
        inits,
        &format!("{p}_dqx"),
        (src_q, &xf),
        (1.0, 0),
        false,
    );
    add_qdq_mm(
        nodes,
        inits,
        &format!("{p}_q"),
        &xf,
        &format!("{p}_qq"),
        d,
        d,
        wq,
        0,
        false,
    );
    add_qdq_mm(
        nodes,
        inits,
        &format!("{p}_k"),
        &xf,
        &format!("{p}_kq"),
        d,
        d,
        wk,
        0,
        false,
    );
    add_qdq_mm(
        nodes,
        inits,
        &format!("{p}_v"),
        &xf,
        &format!("{p}_vq"),
        d,
        d,
        wv,
        0,
        false,
    );
    add_qdq(
        nodes,
        inits,
        &format!("{p}_dqq"),
        (&format!("{p}_qq"), &format!("{p}_qf")),
        (1.0, 0),
        false,
    );
    add_qdq(
        nodes,
        inits,
        &format!("{p}_dqk"),
        (&format!("{p}_kq"), &format!("{p}_kf")),
        (1.0, 0),
        false,
    );
    add_qdq(
        nodes,
        inits,
        &format!("{p}_dqv"),
        (&format!("{p}_vq"), &format!("{p}_vf")),
        (1.0, 0),
        false,
    );
    nodes.push(node(
        "Transpose",
        &format!("{p}_tr"),
        &[&format!("{p}_kf")],
        &[&format!("{p}_kt")],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node(
        "MatMul",
        &format!("{p}_qk"),
        &[&format!("{p}_qf"), &format!("{p}_kt")],
        &[&format!("{p}_sc")],
        vec![],
    ));
    inits.push(tensor_bool(
        &format!("{p}_cm"),
        &[2, 2],
        &[true, false, true, true],
    ));
    inits.push(tensor_f32(&format!("{p}_cz"), &[], &[0.0]));
    nodes.push(node(
        "Where",
        &format!("{p}_wh"),
        &[&format!("{p}_cm"), &format!("{p}_sc"), &format!("{p}_cz")],
        &[&format!("{p}_sm")],
        vec![],
    ));
    nodes.push(node(
        "Relu",
        &format!("{p}_rl"),
        &[&format!("{p}_sm")],
        &[&format!("{p}_sr")],
        vec![],
    ));
    let aw_in = if score_shift > 0 {
        inits.push(tensor_f32(
            &format!("{p}_sd"),
            &[],
            &[(1u32 << score_shift) as f32],
        ));
        nodes.push(node(
            "Div",
            &format!("{p}_sdn"),
            &[&format!("{p}_sr"), &format!("{p}_sd")],
            &[&format!("{p}_sdo")],
            vec![],
        ));
        nodes.push(node(
            "Floor",
            &format!("{p}_sfl"),
            &[&format!("{p}_sdo")],
            &[&format!("{p}_aw")],
            vec![],
        ));
        format!("{p}_aw")
    } else {
        format!("{p}_sr")
    };
    nodes.push(node(
        "MatMul",
        &format!("{p}_av"),
        &[&aw_in, &format!("{p}_vf")],
        &[&format!("{p}_ctx0")],
        vec![],
    ));
    let ctx_f = if ctx_shift > 0 {
        inits.push(tensor_f32(
            &format!("{p}_cd"),
            &[],
            &[(1u32 << ctx_shift) as f32],
        ));
        nodes.push(node(
            "Div",
            &format!("{p}_cdn"),
            &[&format!("{p}_ctx0"), &format!("{p}_cd")],
            &[&format!("{p}_cdo")],
            vec![],
        ));
        nodes.push(node(
            "Floor",
            &format!("{p}_cfl"),
            &[&format!("{p}_cdo")],
            &[&format!("{p}_ctx1")],
            vec![],
        ));
        format!("{p}_ctx1")
    } else {
        format!("{p}_ctx0")
    };
    add_qdq(
        nodes,
        inits,
        &format!("{p}_qctx"),
        (&ctx_f, out_q),
        (1.0, 0),
        true,
    );
}

fn causal_attn_onnx(
    d: usize,
    wq: &[i8],
    wk: &[i8],
    wv: &[i8],
    score_shift: u8,
    ctx_shift: u8,
) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
    emit_causal_attn(
        &mut nodes,
        &mut inits,
        "a",
        "xq",
        "yq",
        d,
        wq,
        wk,
        wv,
        score_shift,
        ctx_shift,
    );
    add_qdq(&mut nodes, &mut inits, "dqy", ("yq", "y"), (1.0, 0), false);
    build_model(
        vec![value_info("x", FLOAT, &[1, 2, d as i64])],
        vec![value_info("y", FLOAT, &[1, 2, d as i64])],
        inits,
        nodes,
    )
}

fn rev_transformer_onnx(
    d: usize,
    wq: &[i8],
    wk: &[i8],
    wv: &[i8],
    fup: &[i8],
    fdn: &[i8],
    score_shift: u8,
) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
    inits.push(tensor_i64("sp", &[2], &[d as i64, d as i64]));
    nodes.push(node(
        "Split",
        "sp0",
        &["xq", "sp"],
        &["a0", "b0"],
        vec![attr_i("axis", 2)],
    ));
    emit_causal_attn(
        &mut nodes,
        &mut inits,
        "ba",
        "b0",
        "aq",
        d,
        wq,
        wk,
        wv,
        score_shift,
        0,
    );
    nodes.push(node("Add", "adda", &["a0", "aq"], &["a1"], vec![]));
    add_qdq(
        &mut nodes,
        &mut inits,
        "dqa1",
        ("a1", "a1f"),
        (1.0, 0),
        false,
    );
    add_qdq_mm(
        &mut nodes, &mut inits, "fu", "a1f", "hq", d, d, fup, -128, true,
    );
    add_qdq(
        &mut nodes,
        &mut inits,
        "dqh",
        ("hq", "hf"),
        (1.0, -128),
        false,
    );
    add_qdq_mm(
        &mut nodes, &mut inits, "fd", "hf", "fq", d, d, fdn, 0, false,
    );
    nodes.push(node("Add", "addb", &["b0", "fq"], &["b1"], vec![]));
    nodes.push(node(
        "Concat",
        "cat0",
        &["a1", "b1"],
        &["j"],
        vec![attr_i("axis", 2)],
    ));
    add_qdq(&mut nodes, &mut inits, "dqy", ("j", "y"), (1.0, 0), false);
    build_model(
        vec![value_info("x", FLOAT, &[1, 2, (2 * d) as i64])],
        vec![value_info("y", FLOAT, &[1, 2, (2 * d) as i64])],
        inits,
        nodes,
    )
}

fn assert_clean_signoff(build: &SiliconBuild) {
    let limits = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    build.verdict().unwrap();
    assert!(build.check.is_clean(), "{}", build.check.summary());
    assert_eq!(build.check.drc.len(), 0);
    assert!(build.check.lvs_error.is_none());
    assert_eq!(build.check.opens, 0);
    assert_eq!(build.check.shorts, 0);
    assert_eq!(
        build.check.transistors as u64,
        build.net.metrics.transistor_count
    );
    assert!(build.net.zero_garbage && build.net.dirty_scratch_bits == 0);
    assert!(build.asta.passed, "{:?}", build.asta.violations);
    let ss = build
        .asta
        .corners
        .iter()
        .find(|c| c.corner == ProcessCorner::Ss)
        .expect("SS corner");
    assert!(ss.worst_rc_to_tramp <= limits.max_rc_to_tramp_ratio);
    assert!(build.asta.balance.raw_delta_c_over_c <= 2.0 / limits.tank_q);
    assert!(
        build.asta.resonant_q.q_breakeven * (1.0 + limits.min_q_breakeven_margin) <= limits.tank_q
    );
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("recant-rev-attn-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn onnx_causal_rev_attention_compiles_to_clean_gf180_gdsii_and_asta() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();

    let bytes_d1 = causal_attn_onnx(1, &[1], &[-1], &[1], 1, 0);
    let opts = SiliconOptions::new(4)
        .with_target(SiliconTarget::RevAttention)
        .with_overflow(SiliconOverflow::ModularWrap);
    let (prog, b1) = compile_onnx("rev_attn_w158_b4", &bytes_d1, opts, &[], lib, &setup).unwrap();
    assert_eq!(prog.stats.classify_regime(), WeightRegime::TernaryW158);
    assert_eq!(prog.stats.mul_taps, 0);
    assert_eq!(prog.stats.dynamic_mul_ops, 6);
    assert_clean_signoff(&b1);

    let zero: Vec<&str> = prog.zero_vars.iter().map(String::as_str).collect();
    let (m, staged) = lower_rc_source_r4lal("rev_attn_w158_b4", &prog.source, 4, &zero).unwrap();
    let direct = synthesize_module(&m, 4, &prog.zero_indices()).unwrap();
    let direct_net = lower_rev_circuit_r4lal(&direct, "rev_attn_w158_b4").unwrap();
    assert!(staged.metrics.raw_staged_ops <= direct_net.metrics.useful_logic_ops);

    let (_, b2) = compile_onnx("rev_attn_w158_b4", &bytes_d1, opts, &[], lib, &setup).unwrap();
    assert_eq!(b1.gds, b2.gds);
    assert_eq!(b1.spice, b2.spice);
    assert_eq!(asta_to_json(&b1.asta), asta_to_json(&b2.asta));

    for sample in [[2u32, 1], [15, 3], [0, 5], [13, 14]] {
        let mut st = vec![0u32; prog.vars.len()];
        st[..2].copy_from_slice(&sample);
        let want = prog.eval_forward(&st).unwrap();
        let got = b1.net.simulate(&st).unwrap();
        assert_eq!(got, want, "attn d=1 forward {sample:?}");
        assert_eq!(b1.net.simulate_reverse(&got).unwrap(), st);
    }

    let w4_d1 = causal_attn_onnx(1, &[5], &[-3], &[7], 1, 0);
    let opts_csd = SiliconOptions::new(4)
        .with_target(SiliconTarget::RevAttention)
        .with_lowering(SiliconLowering::Csd)
        .with_overflow(SiliconOverflow::ModularWrap);
    let opts_mul = opts_csd.with_lowering(SiliconLowering::GeneralMul);
    let (p_csd, b_csd) =
        compile_onnx("rev_attn_w4_csd_b4", &w4_d1, opts_csd, &[], lib, &setup).unwrap();
    let (p_mul, b_mul) =
        compile_onnx("rev_attn_w4_mul_b4", &w4_d1, opts_mul, &[], lib, &setup).unwrap();
    assert_eq!(p_csd.stats.classify_regime(), WeightRegime::GeneralCsd);
    assert_eq!(p_mul.stats.classify_regime(), WeightRegime::GeneralMul);
    assert_clean_signoff(&b_csd);
    assert_clean_signoff(&b_mul);
    assert!(b_csd.net.metrics.transistor_count < b_mul.net.metrics.transistor_count);
    let mut w4_st = vec![0u32; p_csd.vars.len()];
    w4_st[..2].copy_from_slice(&[2, 14]);
    assert_eq!(
        b_csd.net.simulate(&w4_st).unwrap()[p_csd.output_vars.clone()],
        b_mul.net.simulate(&w4_st).unwrap()[p_mul.output_vars.clone()]
    );

    let exact_bytes = causal_attn_onnx(1, &[1], &[1], &[1], 1, 0);
    let ex_reject = SiliconOptions::new(4)
        .with_target(SiliconTarget::RevAttention)
        .with_input_range(-2, 2);
    assert!(compile_onnx("attn_ex4", &exact_bytes, ex_reject, &[], lib, &setup).is_err());
    let ex_ok = SiliconOptions::new(5)
        .with_target(SiliconTarget::RevAttention)
        .with_input_range(-2, 2);
    let (p_ex, b_ex) = compile_onnx("attn_ex5", &exact_bytes, ex_ok, &[], lib, &setup).unwrap();
    assert_eq!(b_ex.arithmetic, "exact_bounded_input");
    assert_eq!(b_ex.input_range, Some((-2, 2)));
    assert!(
        b_ex.to_json().contains("\"input_range\": [-2, 2]"),
        "{}",
        b_ex.to_json()
    );
    assert_clean_signoff(&b_ex);
    for (x0, x1) in [(-2i32, 2i32), (2, 2), (-2, -2), (0, 2)] {
        let mut st_ex = vec![0u32; p_ex.vars.len()];
        st_ex[0] = (x0 as u32) & 0x1f;
        st_ex[1] = (x1 as u32) & 0x1f;
        let got_ex = b_ex.net.simulate(&st_ex).unwrap();
        assert_eq!(got_ex, p_ex.eval_forward(&st_ex).unwrap());
        assert_eq!(b_ex.net.simulate_reverse(&got_ex).unwrap(), st_ex);
    }

    let d2_w4 = causal_attn_onnx(2, &[3, -5, 1, 7], &[-3, 5, 1, -7], &[5, -3, 2, 3], 1, 0);
    for width in [4usize, 6usize] {
        let o_csd = SiliconOptions::new(width)
            .with_target(SiliconTarget::RevAttention)
            .with_lowering(SiliconLowering::Csd)
            .with_overflow(SiliconOverflow::ModularWrap);
        let p_c = recant_onnx::silicon::import(&d2_w4, o_csd).unwrap();
        let p_m =
            recant_onnx::silicon::import(&d2_w4, o_csd.with_lowering(SiliconLowering::GeneralMul))
                .unwrap();
        let zc: Vec<&str> = p_c.zero_vars.iter().map(String::as_str).collect();
        let zm: Vec<&str> = p_m.zero_vars.iter().map(String::as_str).collect();
        let (mc, nc) = lower_rc_source_r4lal("d2_csd", &p_c.source, width, &zc).unwrap();
        let (_, nm) = lower_rc_source_r4lal("d2_mul", &p_m.source, width, &zm).unwrap();
        assert!(nc.zero_garbage && nm.zero_garbage);
        assert!(nc.metrics.transistor_count < nm.metrics.transistor_count);
        if width == 4 {
            let direct = synthesize_module(&mc, width, &p_c.zero_indices()).unwrap();
            let direct_net = lower_rev_circuit_r4lal(&direct, "d2_csd_dir").unwrap();
            assert!(nc.metrics.raw_staged_ops <= direct_net.metrics.useful_logic_ops);
        }
        let mut st = vec![0u32; p_c.vars.len()];
        st[..4].copy_from_slice(&[2, 1, 3, (1u32 << width) - 2]);
        let gc = nc.simulate(&st).unwrap();
        assert_eq!(gc, p_c.eval_forward(&st).unwrap());
        assert_eq!(
            gc[p_c.output_vars.clone()],
            nm.simulate(&st).unwrap()[p_m.output_vars.clone()]
        );
        assert_eq!(nc.simulate_reverse(&gc).unwrap(), st);
    }
}

#[test]
fn onnx_complete_rev_transformer_block_gdsii_and_cli_zero_shim_parity() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();
    let bytes_d1 = rev_transformer_onnx(1, &[1], &[-1], &[1], &[1], &[-1], 1);
    let opts = SiliconOptions::new(4)
        .with_target(SiliconTarget::RevTransformerBlock)
        .with_overflow(SiliconOverflow::ModularWrap);
    let (prog, b1) =
        compile_onnx("rev_xformer_w158_b4", &bytes_d1, opts, &[], lib, &setup).unwrap();
    assert_eq!(prog.stats.classify_regime(), WeightRegime::TernaryW158);
    assert_eq!(prog.stats.mul_taps, 0);
    assert_clean_signoff(&b1);

    let zero: Vec<&str> = prog.zero_vars.iter().map(String::as_str).collect();
    let (m, staged) = lower_rc_source_r4lal("rev_xformer_w158_b4", &prog.source, 4, &zero).unwrap();
    let direct = synthesize_module(&m, 4, &prog.zero_indices()).unwrap();
    let direct_net = lower_rev_circuit_r4lal(&direct, "rev_xformer_w158_b4").unwrap();
    assert!(staged.metrics.raw_staged_ops <= direct_net.metrics.useful_logic_ops);

    for sample in [[3u32, 14, 1, 2], [1, 2, 3, 4], [15, 0, 5, 13]] {
        let mut st = vec![0u32; prog.vars.len()];
        st[..4].copy_from_slice(&sample);
        let want = prog.eval_forward(&st).unwrap();
        let got = b1.net.simulate(&st).unwrap();
        assert_eq!(got, want, "rev_xformer d=1 forward {sample:?}");
        assert_eq!(b1.net.simulate_reverse(&got).unwrap(), st);
    }

    let bytes_d2 = rev_transformer_onnx(
        2,
        &[3, -5, 1, 7],
        &[-3, 5, 1, -7],
        &[5, -3, 2, 3],
        &[3, -5, 1, 7],
        &[-3, 5, 2, -3],
        1,
    );
    let o_csd = SiliconOptions::new(4)
        .with_target(SiliconTarget::RevTransformerBlock)
        .with_lowering(SiliconLowering::Csd)
        .with_overflow(SiliconOverflow::ModularWrap);
    let p_c = recant_onnx::silicon::import(&bytes_d2, o_csd).unwrap();
    let p_m =
        recant_onnx::silicon::import(&bytes_d2, o_csd.with_lowering(SiliconLowering::GeneralMul))
            .unwrap();
    let zc: Vec<&str> = p_c.zero_vars.iter().map(String::as_str).collect();
    let zm: Vec<&str> = p_m.zero_vars.iter().map(String::as_str).collect();
    let (mc, nc) = lower_rc_source_r4lal("xf_d2_csd", &p_c.source, 4, &zc).unwrap();
    let (_, nm) = lower_rc_source_r4lal("xf_d2_mul", &p_m.source, 4, &zm).unwrap();
    assert!(nc.zero_garbage && nm.zero_garbage);
    assert!(nc.metrics.transistor_count < nm.metrics.transistor_count);
    let direct_d2 = synthesize_module(&mc, 4, &p_c.zero_indices()).unwrap();
    let direct_d2_net = lower_rev_circuit_r4lal(&direct_d2, "xf_d2_dir").unwrap();
    assert!(nc.metrics.raw_staged_ops <= direct_d2_net.metrics.useful_logic_ops);
    let mut st2 = vec![0u32; p_c.vars.len()];
    st2[..8].copy_from_slice(&[3, 14, 1, 2, 15, 4, 2, 13]);
    let g2 = nc.simulate(&st2).unwrap();
    assert_eq!(g2, p_c.eval_forward(&st2).unwrap());
    assert_eq!(
        g2[p_c.output_vars.clone()],
        nm.simulate(&st2).unwrap()[p_m.output_vars.clone()]
    );
    assert_eq!(nc.simulate_reverse(&g2).unwrap(), st2);

    let dir = Scratch::new("cli-xformer");
    let onnx_path = dir.0.join("rev_xformer.onnx");
    let out_onnx = dir.0.join("from_onnx");
    let out_rc = dir.0.join("from_rc");
    std::fs::write(&onnx_path, &bytes_d1).unwrap();
    let bin = env!("CARGO_BIN_EXE_recant-rc2gds");

    let run_onnx = Command::new(bin)
        .args([
            onnx_path.to_str().unwrap(),
            "--width",
            "4",
            "--onnx-target",
            "rev-transformer-block",
            "--modular-wrap",
            "--out",
            out_onnx.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_onnx.status.success(),
        "cli onnx failed: {}",
        String::from_utf8_lossy(&run_onnx.stderr)
    );

    let rc_path = out_onnx.join("rev_xformer.rc");
    let mut rc_args = vec![
        rc_path.to_str().unwrap().to_string(),
        "--width".into(),
        "4".into(),
        "--out".into(),
        out_rc.to_str().unwrap().to_string(),
    ];
    for zv in &prog.zero_vars {
        rc_args.push("--zero".into());
        rc_args.push(zv.clone());
    }
    let run_rc = Command::new(bin).args(&rc_args).output().unwrap();
    assert!(
        run_rc.status.success(),
        "cli rc failed: {}",
        String::from_utf8_lossy(&run_rc.stderr)
    );

    for ext in [
        "gds",
        "spice",
        "sim.spice",
        "lvs.spice",
        "lvs-tied.spice",
        "report.json",
        "asta.json",
    ] {
        let a = std::fs::read(out_onnx.join(format!("rev_xformer.{ext}"))).unwrap();
        let b = std::fs::read(out_rc.join(format!("rev_xformer.{ext}"))).unwrap();
        assert_eq!(a, b, "zero-shim mismatch on .{ext}");
    }

    let bad_cli = Command::new(bin)
        .args([
            onnx_path.to_str().unwrap(),
            "--width",
            "4",
            "--input-range",
            "-2:2",
            "--modular-wrap",
            "--out",
            dir.0.join("bad_out").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!bad_cli.status.success());
    let bad_stderr = String::from_utf8_lossy(&bad_cli.stderr);
    assert!(
        bad_stderr.contains("--input-range") && bad_stderr.contains("--modular-wrap"),
        "expected conflicting-flag CLI error, got: {bad_stderr}"
    );

    let ex_path = dir.0.join("attn_ex5.onnx");
    let ex_out = dir.0.join("ex_out");
    std::fs::write(&ex_path, causal_attn_onnx(1, &[1], &[1], &[1], 1, 0)).unwrap();
    let run_ex = Command::new(bin)
        .args([
            ex_path.to_str().unwrap(),
            "--width",
            "5",
            "--onnx-target",
            "rev-attention",
            "--input-range",
            "-2:2",
            "--out",
            ex_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_ex.status.success(),
        "bounded exact CLI failed: {}",
        String::from_utf8_lossy(&run_ex.stderr)
    );
    let ex_report = std::fs::read_to_string(ex_out.join("attn_ex5.report.json")).unwrap();
    assert!(
        ex_report.contains("\"arithmetic\": \"exact_bounded_input\"")
            && ex_report.contains("\"input_range\": [-2, 2]"),
        "{ex_report}"
    );
}
