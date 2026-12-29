use crate::import::{Raw, decode, encode};
use crate::onnx_builder::{
    add_qparams, attr_f, attr_i, attr_ints, build_model, node, tensor_f32, tensor_i8, tensor_i64,
    value_info,
};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir;
use recant_mir::ir::{FlagOp, Instr};
use recant_onnx::emit::{Layout, Rom};
use recant_onnx::tensor::{FLOAT, INT8};
use recant_onnx::{attention, emit, norm};

fn verify(src: &str, layout: &Layout, rom: &Rom, x: &[i32], want: &[i32]) {
    emit::verify(src).unwrap();
    let ast = recant_syntax::parse_checked(src).unwrap();
    let m = recant_mir::lower::lower(&ast).unwrap();
    let cost = recant_mir::cost::infer(&m).main.unwrap();
    assert_eq!(cost.0[recant_mir::cost::class("erased_bits").unwrap()], 0);
    for b in m
        .main
        .blocks
        .iter()
        .chain(m.procs.iter().flat_map(|p| &p.blocks))
    {
        assert!(!b.body.iter().any(|i| matches!(
            i,
            Instr::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            }
        )));
    }
    let checked = recant_mir::wf::check(&m).unwrap();
    let code = recant_backend::compile_mem(&checked, rom.words.len() as u32).unwrap();
    let start = layout.store(x, rom);
    let mut expected = start.clone();
    assert_eq!(layout.output.len(), want.len());
    for (slot, &v) in expected[layout.output.clone()].iter_mut().zip(want) {
        *slot = v as u32;
    }
    let run = |s: &[u32], dir| match code.run_seen(code.load(s, dir), 50_000_000, |_| {}) {
        Outcome::Done(words) => words,
        other => panic!("emulator stopped: {other:?}"),
    };
    let end = run(&start, Dir::Forward);
    assert_eq!(&end[..layout.vars.len()], &expected[..layout.vars.len()]);
    assert_eq!(&end[layout.vars.len()..], &expected[layout.vars.len()..]);
    assert_eq!(run(&end, Dir::Backward), start);
}

struct Graph {
    nodes: Vec<Raw>,
    init: Vec<Raw>,
    qdq: bool,
}

impl Graph {
    fn new() -> Self {
        let mut init = vec![
            tensor_f32("div", &[], &[2.0]),
            tensor_f32("gamma", &[4], &[1.0, 1.0, 1.0, 1.0]),
            tensor_i64("shape", &[4], &[1, 2, 2, 2]),
            tensor_i64("merged", &[3], &[1, 2, 4]),
        ];
        add_qparams(&mut init, "a", 0.25, 0);
        add_qparams(&mut init, "w", 0.5, 0);
        add_qparams(&mut init, "r", 0.125, -128);
        Self {
            nodes: vec![],
            qdq: false,
            init,
        }
    }

    fn op(&mut self, op: &str, ins: &[&str], dst: &str, attrs: Vec<Raw>) -> String {
        self.nodes.push(node(op, dst, ins, &[dst], attrs));
        dst.to_string()
    }

    fn norm(&mut self, op: &str, src: &str, dst: &str) -> String {
        let f = self.op(
            "DequantizeLinear",
            &[src, "a_s", "a_z"],
            &format!("{dst}f"),
            vec![],
        );
        let n = self.op(
            op,
            &[&f, "gamma"],
            &format!("{dst}n"),
            vec![attr_f("epsilon", 0.0)],
        );
        self.op("QuantizeLinear", &[&n, "a_s", "a_z"], dst, vec![])
    }

    fn projection(&mut self, src: &str, dst: &str, w: &[i8]) -> String {
        let wt = format!("{dst}_wt");
        self.init.push(tensor_i8(&wt, &[4, 4], w));
        if self.qdq {
            let x = self.op(
                "DequantizeLinear",
                &[src, "a_s", "a_z"],
                &format!("{dst}_x"),
                vec![],
            );
            let wf = self.op(
                "DequantizeLinear",
                &[&wt, "w_s", "w_z"],
                &format!("{dst}_w"),
                vec![],
            );
            let dot = self.op("MatMul", &[&x, &wf], &format!("{dst}_dot"), vec![]);
            return self.op("QuantizeLinear", &[&dot, "a_s", "a_z"], dst, vec![]);
        }
        self.op(
            "QLinearMatMul",
            &[src, "a_s", "a_z", &wt, "w_s", "w_z", "a_s", "a_z"],
            dst,
            vec![],
        )
    }

    fn attention(&mut self, src: &str, tag: &str, split: bool) -> String {
        let mut parts = vec![];
        for (name, weights) in [
            ("q", [2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2]),
            ("k", [1, 2, 0, 0, 0, -1, 1, 0, 0, 0, 2, 0, 1, 0, 0, 1]),
            ("v", [1, 0, 1, 0, 0, 2, 0, 1, 0, 0, -1, 0, 1, 0, 0, 2]),
        ] {
            let id = format!("{tag}{name}");
            let proj = self.projection(src, &id, &weights);
            let v = self.op(
                "DequantizeLinear",
                &[&proj, "a_s", "a_z"],
                &format!("{id}f"),
                vec![],
            );
            if split {
                let mut outputs = [format!("{id}0"), format!("{id}1")];
                self.nodes.push(node(
                    "Split",
                    &format!("{id}s"),
                    &[&v],
                    &[&outputs[0], &outputs[1]],
                    vec![attr_i("axis", -1), attr_i("num_outputs", 2)],
                ));
                if name == "k" {
                    for out in &mut outputs {
                        *out = self.op(
                            "Transpose",
                            &[out],
                            &format!("{out}t"),
                            vec![attr_ints("perm", &[0, 2, 1])],
                        );
                    }
                }
                parts.push(outputs.to_vec());
            } else {
                let shape = self.op("Reshape", &[&v, "shape"], &format!("{id}s"), vec![]);
                let perm = if name == "k" {
                    [0, 2, 3, 1]
                } else {
                    [0, 2, 1, 3]
                };
                parts.push(vec![self.op(
                    "Transpose",
                    &[&shape],
                    &format!("{id}t"),
                    vec![attr_ints("perm", &perm)],
                )]);
            }
        }
        let mut ctx = vec![];
        for i in 0..parts[0].len() {
            let score = self.op(
                "MatMul",
                &[&parts[0][i], &parts[1][i]],
                &format!("{tag}score{i}"),
                vec![],
            );
            let scaled = self.op("Div", &[&score, "div"], &format!("{tag}scaled{i}"), vec![]);
            let sm = self.op(
                "Softmax",
                &[&scaled],
                &format!("{tag}sm{i}"),
                vec![attr_i("axis", -1)],
            );
            ctx.push(self.op(
                "MatMul",
                &[&sm, &parts[2][i]],
                &format!("{tag}ctx{i}"),
                vec![],
            ));
        }
        let join = format!("{tag}joined");
        if split {
            self.op(
                "Concat",
                &[&ctx[0], &ctx[1]],
                &join,
                vec![attr_i("axis", -1)],
            );
        } else {
            let tr = self.op(
                "Transpose",
                &[&ctx[0]],
                &format!("{tag}tr"),
                vec![attr_ints("perm", &[0, 2, 1, 3])],
            );
            self.op("Reshape", &[&tr, "merged"], &join, vec![]);
        }
        let q = self.op(
            "QuantizeLinear",
            &[&join, "a_s", "a_z"],
            &format!("{tag}cq"),
            vec![],
        );
        self.projection(
            &q,
            &format!("{tag}out"),
            &[2, 0, 0, 1, 0, 1, -1, 0, 1, 0, 2, 0, 0, 1, 0, 2],
        )
    }

    fn finish(self, out: &str, d: i64, ty: i32) -> Vec<u8> {
        let dims = [1, 2, d];
        let mut model = decode(&build_model(
            vec![value_info("x", ty, &dims)],
            vec![value_info(out, ty, &dims)],
            self.init,
            self.nodes,
        ));
        model.set(1, Raw::V(11));
        model.edit(8, |_| true, |opset| opset.set(2, Raw::V(23)));
        encode(&model)
    }
}

fn mha(split: bool) -> Vec<u8> {
    let mut g = Graph::new();
    let y = g.attention("x", "m", split);
    g.finish(&y, 4, INT8)
}

#[test]
fn multi_head_emulator() {
    let x = [8, -6, 3, 1, -4, 10, 5, -12];
    let mut outputs = vec![];
    for split in [false, true] {
        let p = attention::import(&mha(split)).unwrap();
        let attention::AttnSpec::MultiHead(block) = &p.spec else {
            panic!()
        };
        assert_eq!((block.num_heads, block.attn.d_k), (2, 2));
        let y = attention::eval_multi_head(block, &x);
        assert_eq!(y, [-5, 0, -4, -7, 2, -6, -1, -5]);
        verify(&p.source, &p.layout, &p.rom, &x, &y);
        outputs.push(y);
    }
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn normalization_emulator() {
    for op in ["RMSNormalization", "LayerNormalization"] {
        let mut g = Graph::new();
        let y = g.norm(op, "x", "y");
        let p = norm::import(&g.finish(&y, 4, INT8)).unwrap();
        let x = [0, 0, 0, 0, -128, 127, 3, -4];
        let y = norm::eval(&p.norm, &x);
        assert_eq!(y, [0, 0, 0, 0, -6, 6, 0, 0]);
        verify(&p.source, &p.layout, &p.rom, &x, &y);
    }
}

#[test]
fn layer_norm_affine_and_constant_rows() {
    let mut g = Graph::new();
    add_qparams(&mut g.init, "offset", 0.5, -7);
    g.init.push(tensor_f32("g", &[4], &[1.0, -1.0, 0.0, 2.0]));
    g.init.push(tensor_f32("b", &[4], &[0.0, 0.5, -0.5, 1.0]));
    g.op(
        "QuantizeLinear",
        &["x", "offset_s", "offset_z"],
        "xq",
        vec![],
    );
    g.op(
        "DequantizeLinear",
        &["xq", "offset_s", "offset_z"],
        "xf",
        vec![],
    );
    g.op(
        "LayerNormalization",
        &["xf", "g", "b"],
        "n",
        vec![attr_i("axis", 2)],
    );
    g.op(
        "QuantizeLinear",
        &["n", "offset_s", "offset_z"],
        "q",
        vec![],
    );
    g.op(
        "DequantizeLinear",
        &["q", "offset_s", "offset_z"],
        "y",
        vec![],
    );
    let p = norm::import(&g.finish("y", 4, FLOAT)).unwrap();
    let x = [-7, -7, -7, -7, 3, 3, 7, 7];
    let y = norm::eval(&p.norm, &x);
    assert_eq!(y, [-7, -6, -8, -5, -9, -4, -8, -1]);
    verify(&p.source, &p.layout, &p.rom, &x, &y);
}

#[test]
fn qdq_projections_with_float_boundaries() {
    let mut g = Graph::new();
    g.qdq = true;
    let src = g.op("QuantizeLinear", &["x", "a_s", "a_z"], "head", vec![]);
    let result = g.attention(&src, "m", false);
    let y = g.op("DequantizeLinear", &[&result, "a_s", "a_z"], "y", vec![]);
    let p = attention::import(&g.finish(&y, 4, FLOAT)).unwrap();
    let x = [8, -6, 3, 1, -4, 10, 5, -12];
    verify(
        &p.source,
        &p.layout,
        &p.rom,
        &x,
        &[-5, 0, -4, -7, 2, -6, -1, -5],
    );
}

mod parked;
mod refusal;
mod roofline;
mod ternary;

pub(super) fn stack(layers: usize, ty: i32) -> Vec<u8> {
    let mut g = Graph::new();
    let src = if ty == FLOAT {
        g.op("QuantizeLinear", &["x", "a_s", "a_z"], "head", vec![])
    } else {
        "x".into()
    };
    g.nodes.push(node(
        "Split",
        "split",
        &[&src],
        &["a", "b"],
        vec![attr_i("axis", -1), attr_i("num_outputs", 2)],
    ));
    let (mut a, mut b) = ("a".to_string(), "b".to_string());
    for i in 0..layers {
        let x2 = g.norm("RMSNormalization", &b, &format!("f{i}"));
        let f = g.attention(&x2, &format!("m{i}"), i % 2 == 1);
        a = g.op("Add", &[&a, &f], &format!("a{i}"), vec![]);
        let y1 = g.norm("LayerNormalization", &a, &format!("g{i}"));
        let data = g.op(
            "DequantizeLinear",
            &[&y1, "a_s", "a_z"],
            &format!("in{i}"),
            vec![],
        );
        let wt = format!("w{i}");
        g.init.push(tensor_i8(
            &wt,
            &[4, 3],
            &[1, 2, -3, -3, 1, 0, 1, 0, 1, -1, 2, -1],
        ));
        let w = g.op(
            "DequantizeLinear",
            &[&wt, "w_s", "w_z"],
            &format!("weight{i}"),
            vec![],
        );
        let h = g.op("MatMul", &[&data, &w], &format!("h{i}"), vec![]);
        let relu = g.op("Relu", &[&h], &format!("relu{i}"), vec![]);
        let hq = g.op(
            "QuantizeLinear",
            &[&relu, "r_s", "r_z"],
            &format!("hq{i}"),
            vec![],
        );
        let wt2 = format!("down{i}");
        g.init.push(tensor_i8(
            &wt2,
            &[3, 4],
            &[1, 2, -3, 4, 1, -2, 1, 1, -2, 1, 3, -1],
        ));
        let delta = g.op(
            "QLinearMatMul",
            &[&hq, "r_s", "r_z", &wt2, "w_s", "w_z", "a_s", "a_z"],
            &format!("delta{i}"),
            vec![],
        );
        b = g.op("Add", &[&delta, &b], &format!("b{i}"), vec![]);
    }
    let mut y = g.op("Concat", &[&a, &b], "joined", vec![attr_i("axis", 2)]);
    if ty == FLOAT {
        y = g.op("DequantizeLinear", &[&y, "a_s", "a_z"], "y", vec![]);
    }
    g.finish(&y, 8, ty)
}

#[test]
fn stack_emulator() {
    use recant_onnx::rev_transformer::{forward, import, inverse};
    let x = [
        127, -128, 3, 2, 127, -128, 3, 1, 4, 1, -128, 127, -128, 127, 5, -12,
    ];
    let mut sizes = vec![];
    for (layers, ty) in [(1, INT8), (2, FLOAT)] {
        let p = import(&stack(layers, ty)).unwrap();
        assert_eq!(p.net.blocks.len(), layers);
        assert_eq!(p.layout.input, p.layout.output);
        sizes.push(p.layout.vars.len());
        let y = forward(&p.net, &x);
        assert_ne!(y, x);
        assert!(x.iter().zip(&y).any(|(a, b)| (a - b).abs() > 128));
        assert_eq!(inverse(&p.net, &y), x);
        verify(&p.source, &p.layout, &p.rom, &x, &y);
    }
    assert_eq!(sizes[0], sizes[1]);
}
