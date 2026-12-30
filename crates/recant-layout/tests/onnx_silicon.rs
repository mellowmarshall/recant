#![doc = "End-to-end ONNX -> .rc -> R4LAL-2W -> checked GF180MCU GDSII + SPICE + A-STA tests."]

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
use recant_onnx::linear;
use recant_onnx::proto;
use recant_onnx::revnet;
use recant_onnx::silicon::{SiliconLowering, SiliconOptions, SiliconOverflow, WeightRegime};
use recant_onnx::tensor::{FLOAT, INT8, INT64};

#[derive(Clone)]
enum Raw {
    V(u64),
    F32(u32),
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
            Raw::F32(_) => 5,
        };
        varint(((u64::from(*num)) << 3) | wt, &mut out);
        match val {
            Raw::V(v) => varint(*v, &mut out),
            Raw::F32(bits) => out.extend_from_slice(&bits.to_le_bytes()),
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

fn attr_i(name: &str, v: i64) -> Raw {
    Raw::B(encode(&[
        (1, text(name)),
        (3, Raw::V(v as u64)),
        (20, Raw::V(2)),
    ]))
}

fn attr_f(name: &str, v: f32) -> Raw {
    Raw::B(encode(&[
        (1, text(name)),
        (2, Raw::F32(v.to_bits())),
        (20, Raw::V(1)),
    ]))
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

fn add_qparams(inits: &mut Vec<Raw>, prefix: &str, scale: f32, zp: i8) {
    inits.push(tensor_f32(&format!("{prefix}_s"), &[], &[scale]));
    inits.push(tensor_i8(&format!("{prefix}_z"), &[], &[zp]));
}

fn add_qdq(
    nodes: &mut Vec<Raw>,
    inits: &mut Vec<Raw>,
    prefix: &str,
    (src, dst): (&str, &str),
    (scale, zp): (f32, i8),
    quantize: bool,
) {
    add_qparams(inits, prefix, scale, zp);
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

fn build_model(inputs: Vec<Raw>, outputs: Vec<Raw>, inits: Vec<Raw>, nodes: Vec<Raw>) -> Vec<u8> {
    let mut gf = Vec::new();
    for n in nodes {
        gf.push((1, n));
    }
    gf.push((2, text("recant_silicon_graph")));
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

fn qlinear_proj_onnx(k: usize, n: usize, weights_col_major: &[i8]) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qparams(&mut inits, "qa", 0.5, 0);
    add_qparams(&mut inits, "qw", 1.0, 0);
    add_qparams(&mut inits, "qy", 0.5, 0);
    inits.push(tensor_i8("w", &[k as i64, n as i64], weights_col_major));
    nodes.push(node(
        "QLinearMatMul",
        "proj",
        &["x", "qa_s", "qa_z", "w", "qw_s", "qw_z", "qy_s", "qy_z"],
        &["y"],
        vec![],
    ));
    build_model(
        vec![value_info("x", INT8, &[1, k as i64])],
        vec![value_info("y", INT8, &[1, n as i64])],
        inits,
        nodes,
    )
}

fn qdq_relu_onnx(w: i8) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    add_qdq(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (0.5, 0), false);
    inits.push(tensor_i8("wq", &[1, 1], &[w]));
    add_qdq(&mut nodes, &mut inits, "dqw", ("wq", "wf"), (1.0, 0), false);
    nodes.push(node(
        "Gemm",
        "gemm0",
        &["xf", "wf"],
        &["gf"],
        vec![
            attr_f("alpha", 1.0),
            attr_f("beta", 1.0),
            attr_i("transB", 1),
        ],
    ));
    nodes.push(node("Relu", "relu0", &["gf"], &["rf"], vec![]));
    add_qdq(
        &mut nodes,
        &mut inits,
        "qy",
        ("rf", "yq"),
        (0.5, -128),
        true,
    );
    add_qdq(
        &mut nodes,
        &mut inits,
        "dqy",
        ("yq", "y"),
        (0.5, -128),
        false,
    );
    build_model(
        vec![value_info("x", FLOAT, &[1, 1])],
        vec![value_info("y", FLOAT, &[1, 1])],
        inits,
        nodes,
    )
}

fn revnet_block_onnx(
    d: usize,
    wf_row_major: &[i8],
    wg_row_major: &[i8],
    wg2_row_major: Option<&[i8]>,
) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    let total = (2 * d) as i64;
    add_qdq(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    inits.push(tensor_i64("sp", &[2], &[d as i64, d as i64]));
    nodes.push(node(
        "Split",
        "split0",
        &["xq", "sp"],
        &["a0", "b0"],
        vec![attr_i("axis", 1)],
    ));
    add_qdq(
        &mut nodes,
        &mut inits,
        "dqb",
        ("b0", "b0f"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i8("wf", &[d as i64, d as i64], wf_row_major));
    add_qdq(
        &mut nodes,
        &mut inits,
        "dqwf",
        ("wf", "wff"),
        (1.0, 0),
        false,
    );
    nodes.push(node(
        "Gemm",
        "gemm_f",
        &["b0f", "wff"],
        &["ff"],
        vec![
            attr_f("alpha", 1.0),
            attr_f("beta", 1.0),
            attr_i("transB", 1),
        ],
    ));
    add_qdq(&mut nodes, &mut inits, "qf", ("ff", "fq"), (0.5, 0), true);
    nodes.push(node("Add", "add_f", &["a0", "fq"], &["a1"], vec![]));

    add_qdq(
        &mut nodes,
        &mut inits,
        "dqa",
        ("a1", "a1f"),
        (0.5, 0),
        false,
    );
    let g_out = if let Some(wg2) = wg2_row_major {
        inits.push(tensor_i8("wg1", &[d as i64, d as i64], wg_row_major));
        add_qdq(
            &mut nodes,
            &mut inits,
            "dqwg1",
            ("wg1", "wg1f"),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "Gemm",
            "gemm_g1",
            &["a1f", "wg1f"],
            &["g1f"],
            vec![
                attr_f("alpha", 1.0),
                attr_f("beta", 1.0),
                attr_i("transB", 1),
            ],
        ));
        nodes.push(node("Relu", "relu_g1", &["g1f"], &["r1f"], vec![]));
        add_qdq(
            &mut nodes,
            &mut inits,
            "qg1",
            ("r1f", "h1q"),
            (0.5, -128),
            true,
        );
        add_qdq(
            &mut nodes,
            &mut inits,
            "dqg1",
            ("h1q", "h1f"),
            (0.5, -128),
            false,
        );
        inits.push(tensor_i8("wg2", &[d as i64, d as i64], wg2));
        add_qdq(
            &mut nodes,
            &mut inits,
            "dqwg2",
            ("wg2", "wg2f"),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "Gemm",
            "gemm_g2",
            &["h1f", "wg2f"],
            &["g2f"],
            vec![
                attr_f("alpha", 1.0),
                attr_f("beta", 1.0),
                attr_i("transB", 1),
            ],
        ));
        add_qdq(&mut nodes, &mut inits, "qg2", ("g2f", "gq"), (0.5, 0), true);
        "gq"
    } else {
        inits.push(tensor_i8("wg", &[d as i64, d as i64], wg_row_major));
        add_qdq(
            &mut nodes,
            &mut inits,
            "dqwg",
            ("wg", "wgf"),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "Gemm",
            "gemm_g",
            &["a1f", "wgf"],
            &["gf"],
            vec![
                attr_f("alpha", 1.0),
                attr_f("beta", 1.0),
                attr_i("transB", 1),
            ],
        ));
        add_qdq(&mut nodes, &mut inits, "qg", ("gf", "gq"), (0.5, 0), true);
        "gq"
    };
    nodes.push(node("Add", "add_g", &["b0", g_out], &["b1"], vec![]));

    nodes.push(node(
        "Concat",
        "concat0",
        &["a1", "b1"],
        &["joined"],
        vec![attr_i("axis", 1)],
    ));
    add_qdq(
        &mut nodes,
        &mut inits,
        "dqy",
        ("joined", "y"),
        (0.5, 0),
        false,
    );
    build_model(
        vec![value_info("x", FLOAT, &[1, total])],
        vec![value_info("y", FLOAT, &[1, total])],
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
            std::env::temp_dir().join(format!("recant-onnx-gds-{tag}-{}", std::process::id()));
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
fn onnx_projections_w158_shift_add_csd_and_mul_compile_to_clean_gf180_gdsii() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();
    let w158_4 = [1i8, -1, 0, -1, 1, 1];
    let w2_4 = [2i8, -1, 0, -2, 1, 2];
    let w4_4 = [3i8, -5, 0, -7, 3, 6];
    let w158_8 = [1i8, -1, 0, 1];
    let w2_8 = [2i8, -1, 0, -2];
    let w4_8 = [3i8, -5, 0, 6];

    let mut builds = Vec::new();
    for (name, w4_mat, w8_mat, lowering, want_regime) in [
        (
            "proj_w158",
            &w158_4[..],
            &w158_8[..],
            SiliconLowering::Csd,
            WeightRegime::TernaryW158,
        ),
        (
            "proj_pow2",
            &w2_4[..],
            &w2_8[..],
            SiliconLowering::Csd,
            WeightRegime::ShiftAddPow2,
        ),
        (
            "proj_w4_csd",
            &w4_4[..],
            &w4_8[..],
            SiliconLowering::Csd,
            WeightRegime::GeneralCsd,
        ),
        (
            "proj_w4_mul",
            &w4_4[..],
            &w4_8[..],
            SiliconLowering::GeneralMul,
            WeightRegime::GeneralMul,
        ),
    ] {
        let bytes4 = qlinear_proj_onnx(3, 2, w4_mat);
        let opts4 = SiliconOptions::new(4)
            .with_lowering(lowering)
            .with_overflow(SiliconOverflow::ModularWrap);
        let (prog, build) =
            compile_onnx(&format!("{name}_w4"), &bytes4, opts4, &[], lib, &setup).unwrap();
        assert_eq!(prog.stats.classify_regime(), want_regime);
        assert_eq!(build.arithmetic, "modular_wrap");
        assert!(build.to_json().contains("\"arithmetic\": \"modular_wrap\""));
        assert!(asta_to_json(&build.asta).contains("\"arithmetic\":\"modular_wrap\""));
        assert_clean_signoff(&build);
        assert!(build.worst_rail_cap_f > 0.0);

        for x0 in 0..16u32 {
            for x1 in 0..16u32 {
                let x2 = (x0.wrapping_mul(3) ^ x1) & 0xf;
                let store = vec![x0, x1, x2, (x0 + 1) & 0xf, (x1 + 7) & 0xf];
                let want = prog.eval_forward(&store).unwrap();
                let got = build.net.simulate(&store).unwrap();
                assert_eq!(got, want, "{name} {store:?}");
                assert_eq!(build.net.simulate_reverse(&got).unwrap(), store);
            }
        }

        let bytes8 = qlinear_proj_onnx(2, 2, w8_mat);
        let layers8 = linear::parse(&proto::model(&bytes8).unwrap()).unwrap();
        let opts8 = SiliconOptions::new(8)
            .with_lowering(lowering)
            .with_overflow(SiliconOverflow::ModularWrap);
        let (prog8, build8) =
            compile_onnx(&format!("{name}_w8"), &bytes8, opts8, &[], lib, &setup).unwrap();
        assert_eq!(prog8.stats.classify_regime(), want_regime);
        assert_clean_signoff(&build8);
        for x in [[0i32, 0], [3, -2], [-5, 6], [7, -4], [-11, 9]] {
            let want_onnx = linear::eval(&layers8, &x);
            let st: Vec<u32> = x.iter().map(|&v| (v as u8) as u32).chain([0, 0]).collect();
            let got = build8.net.simulate(&st).unwrap();
            let got_i8: Vec<i32> = got[prog8.output_vars.clone()]
                .iter()
                .map(|&v| i32::from(v as u8 as i8))
                .collect();
            assert_eq!(got_i8, want_onnx, "{name} w=8 ONNX mismatch {x:?}");
            assert_eq!(build8.net.simulate_reverse(&got).unwrap(), st);
        }
        builds.push((build, build8));
    }

    let ((b158_4, b158_8), (b2_4, b2_8), (bcsd_4, bcsd_8), (bmul_4, bmul_8)) =
        (&builds[0], &builds[1], &builds[2], &builds[3]);
    let area = |b: &SiliconBuild| b.width_um * b.height_um;
    for (label, t, s, csd, mul) in [
        ("w=4", b158_4, b2_4, bcsd_4, bmul_4),
        ("w=8", b158_8, b2_8, bcsd_8, bmul_8),
    ] {
        assert!(
            csd.net.metrics.transistor_count < mul.net.metrics.transistor_count,
            "{label}: CSD must beat GeneralMul"
        );
        assert!(area(csd) < area(mul), "{label}: CSD area must beat Mul");
        assert!(
            t.net.metrics.transistor_count < csd.net.metrics.transistor_count,
            "{label}"
        );
        assert!(
            s.net.metrics.transistor_count < csd.net.metrics.transistor_count,
            "{label}"
        );
        assert!(area(t) < area(csd), "{label}");
        assert!(area(s) < area(csd), "{label}");
    }
}

#[test]
fn onnx_exact_mode_gdsii_and_dirty_scratch_verdict_gate() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();
    let bytes = qdq_relu_onnx(2);

    assert!(compile_onnx("relu_w8", &bytes, SiliconOptions::new(8), &[], lib, &setup).is_err());

    let (prog9, mut build9) = compile_onnx(
        "relu_exact_w9",
        &bytes,
        SiliconOptions::new(9),
        &[],
        lib,
        &setup,
    )
    .unwrap();
    assert_eq!(prog9.overflow, SiliconOverflow::Exact);
    assert_eq!(build9.arithmetic, "exact_no_overflow");
    assert!(
        build9
            .to_json()
            .contains("\"arithmetic\": \"exact_no_overflow\"")
    );
    assert!(asta_to_json(&build9.asta).contains("\"arithmetic\":\"exact_no_overflow\""));
    assert_clean_signoff(&build9);

    let got = build9.net.simulate(&[100, 0, 0]).unwrap();
    assert_eq!(got[1], 72);
    assert_eq!(build9.net.simulate_reverse(&got).unwrap(), vec![100, 0, 0]);

    build9.net.zero_garbage = false;
    build9.net.dirty_scratch_bits = 1;
    let verdict_err = build9.verdict().unwrap_err();
    assert!(verdict_err.contains("dirty scratch"), "{verdict_err}");
}

#[test]
fn onnx_revffn_and_randomized_graphs_preserve_useful_ops_and_zero_garbage() {
    let ffn_cases = [
        (
            "revffn_relu_w158_b4",
            4usize,
            revnet_block_onnx(2, &[1, 0, -1, 1], &[1, -1, 0, 1], Some(&[1, 0, -1, 1])),
        ),
        (
            "revffn_relu_w158_b8",
            8usize,
            revnet_block_onnx(2, &[1, 0, -1, 1], &[1, -1, 0, 1], Some(&[1, 0, -1, 1])),
        ),
        (
            "revffn_relu_w2_b8",
            8usize,
            revnet_block_onnx(2, &[2, 0, -1, 2], &[2, -1, 0, 2], Some(&[1, 0, -2, 2])),
        ),
    ];
    for (name, width, bytes) in ffn_cases {
        let prog = recant_onnx::silicon::import(
            &bytes,
            SiliconOptions::new(width).with_overflow(SiliconOverflow::ModularWrap),
        )
        .unwrap();
        let zero: Vec<&str> = prog.zero_vars.iter().map(String::as_str).collect();
        let (m, staged) = lower_rc_source_r4lal(name, &prog.source, width, &zero).unwrap();
        let direct = synthesize_module(&m, width, &prog.zero_indices()).unwrap();
        let direct_net = lower_rev_circuit_r4lal(&direct, name).unwrap();
        assert!(
            staged.zero_garbage && staged.dirty_scratch_bits == 0,
            "{name} clean netlist must prove zero_garbage"
        );
        assert!(
            staged.metrics.useful_logic_ops <= direct_net.metrics.useful_logic_ops,
            "{name}: staged ops {} > direct ops {}",
            staged.metrics.useful_logic_ops,
            direct_net.metrics.useful_logic_ops
        );
    }

    let mut seed = 0x5eed_cafe_1234_5678u64;
    let mut next_w = |range: i8| -> i8 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let span = i32::from(range) * 2 + 1;
        (((seed >> 33) as i32).rem_euclid(span) - i32::from(range)) as i8
    };
    for case in 0..120usize {
        let wf = [next_w(7), next_w(7), next_w(7), next_w(7)];
        let wg1 = [next_w(7), next_w(7), next_w(7), next_w(7)];
        let wg2 = [next_w(3), next_w(3), next_w(3), next_w(3)];
        let use_relu = case % 2 == 0;
        let width = if case % 3 == 0 { 8 } else { 4 };
        let bytes = if case % 4 == 0 {
            qlinear_proj_onnx(3, 2, &[wf[0], wf[1], wf[2], wg1[0], wg1[1], wg1[2]])
        } else {
            revnet_block_onnx(2, &wf, &wg1, use_relu.then_some(&wg2[..]))
        };
        let lowering = if case % 5 == 0 {
            SiliconLowering::GeneralMul
        } else {
            SiliconLowering::Csd
        };
        let prog = recant_onnx::silicon::import(
            &bytes,
            SiliconOptions::new(width)
                .with_lowering(lowering)
                .with_overflow(SiliconOverflow::ModularWrap),
        )
        .unwrap();
        let zero: Vec<&str> = prog.zero_vars.iter().map(String::as_str).collect();
        let tag = format!("rand_{case}_w{width}");
        let (m, staged) = lower_rc_source_r4lal(&tag, &prog.source, width, &zero).unwrap();
        assert!(
            staged.zero_garbage && staged.dirty_scratch_bits == 0,
            "{tag} reported dirty scratch ({})",
            staged.dirty_scratch_bits
        );
        let direct = synthesize_module(&m, width, &prog.zero_indices()).unwrap();
        if let Ok(direct_net) = lower_rev_circuit_r4lal(&direct, &tag) {
            assert!(
                staged.metrics.useful_logic_ops <= direct_net.metrics.useful_logic_ops,
                "{tag}: staged ops {} > direct ops {}",
                staged.metrics.useful_logic_ops,
                direct_net.metrics.useful_logic_ops
            );
        }
    }
}

#[test]
fn onnx_revnet_coupling_blocks_verify_exhaustively_and_match_cli_zero_shim_determinism() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();
    let bytes = revnet_block_onnx(2, &[1, -1, 0, 1], &[-1, 0, 1, -1], None);
    let net = revnet::parse(&proto::model(&bytes).unwrap()).unwrap();
    let opts4 = SiliconOptions::new(4).with_overflow(SiliconOverflow::ModularWrap);
    let (prog, b1) = compile_onnx("revnet_w158", &bytes, opts4, &[], lib, &setup).unwrap();
    assert_eq!(prog.stats.classify_regime(), WeightRegime::TernaryW158);
    assert_eq!(prog.stats.mul_taps, 0);
    assert_clean_signoff(&b1);

    for a0 in 0..16u32 {
        for a1 in 0..16u32 {
            let b0 = (a0 ^ 0x5) & 0xf;
            let b1_in = (a1.wrapping_add(3)) & 0xf;
            let st = vec![a0, a1, b0, b1_in];
            let want = prog.eval_forward(&st).unwrap();
            let got = b1.net.simulate(&st).unwrap();
            assert_eq!(got, want, "{st:?}");
            assert_eq!(b1.net.simulate_reverse(&got).unwrap(), st);
        }
    }

    let (_, b2) = compile_onnx("revnet_w158", &bytes, opts4, &[], lib, &setup).unwrap();
    assert_eq!(b1.gds, b2.gds, "GDSII determinism");
    assert_eq!(b1.spice, b2.spice, "SPICE determinism");
    assert_eq!(
        asta_to_json(&b1.asta),
        asta_to_json(&b2.asta),
        "A-STA determinism"
    );

    let relu_bytes = revnet_block_onnx(2, &[1, 0, -1, 1], &[1, -1, 0, 1], Some(&[1, 0, -1, 1]));
    let (prog_r, br) =
        compile_onnx("revnet_relu_w158", &relu_bytes, opts4, &[], lib, &setup).unwrap();
    assert_eq!(prog_r.stats.mul_taps, 0);
    assert_eq!(prog_r.stats.relu_ops, 2);
    assert_clean_signoff(&br);
    for sample in [
        [0u32, 0, 0, 0],
        [3, 14, 5, 9],
        [15, 7, 8, 2],
        [6, 11, 1, 13],
    ] {
        let mut st = sample.to_vec();
        st.resize(prog_r.vars.len(), 0);
        let want = prog_r.eval_forward(&st).unwrap();
        let got = br.net.simulate(&st).unwrap();
        assert_eq!(got, want, "relu revnet {sample:?}");
        assert_eq!(br.net.simulate_reverse(&got).unwrap(), st);
    }

    let opts8 = SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap);
    let (prog8, b8) = compile_onnx("revnet_w158_b8", &bytes, opts8, &[], lib, &setup).unwrap();
    assert_clean_signoff(&b8);
    for sample in [
        [0i32, 0, 0, 0],
        [5, -3, 2, -4],
        [-7, 4, -6, 3],
        [12, -9, 8, -5],
    ] {
        let want = revnet::eval_forward(&net, &sample);
        let st: Vec<u32> = sample.iter().map(|&v| (v as u8) as u32).collect();
        let got = b8.net.simulate(&st).unwrap();
        let got_i8: Vec<i32> = got[prog8.output_vars.clone()]
            .iter()
            .map(|&v| i32::from(v as u8 as i8))
            .collect();
        assert_eq!(got_i8, want);
        assert_eq!(b8.net.simulate_reverse(&got).unwrap(), st);
    }

    let dir = Scratch::new("cli-parity");
    let onnx_path = dir.0.join("revnet_w158.onnx");
    let out_onnx = dir.0.join("from_onnx");
    let out_rc = dir.0.join("from_rc");
    std::fs::write(&onnx_path, &bytes).unwrap();
    let bin = env!("CARGO_BIN_EXE_recant-rc2gds");

    let run_strict_fail = Command::new(bin)
        .args([
            onnx_path.to_str().unwrap(),
            "--width",
            "4",
            "--out",
            out_onnx.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !run_strict_fail.status.success(),
        "narrow w=4 ONNX without --modular-wrap must fail closed"
    );

    let run_onnx = Command::new(bin)
        .args([
            onnx_path.to_str().unwrap(),
            "--width",
            "4",
            "--modular-wrap",
            "--out",
            out_onnx.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_onnx.status.success(),
        "onnx cli failed: {}",
        String::from_utf8_lossy(&run_onnx.stderr)
    );

    let emitted_rc = out_onnx.join("revnet_w158.rc");
    let run_rc = Command::new(bin)
        .args([
            emitted_rc.to_str().unwrap(),
            "--width",
            "4",
            "--out",
            out_rc.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_rc.status.success(),
        "emitted .rc cli failed: {}",
        String::from_utf8_lossy(&run_rc.stderr)
    );

    for ext in [
        "gds",
        "spice",
        "sim.spice",
        "lvs.spice",
        "report.json",
        "asta.json",
    ] {
        let a = std::fs::read(out_onnx.join(format!("revnet_w158.{ext}"))).unwrap();
        let b = std::fs::read(out_rc.join(format!("revnet_w158.{ext}"))).unwrap();
        assert_eq!(a, b, "zero-shim mismatch on .{ext}");
    }

    let bad_cli = Command::new(bin)
        .args([
            emitted_rc.to_str().unwrap(),
            "--width",
            "4",
            "--modular-wrap",
            "--out",
            out_rc.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !bad_cli.status.success(),
        "rc input with --modular-wrap must fail"
    );
}
