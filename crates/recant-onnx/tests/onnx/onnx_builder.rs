use crate::import::{Msg, Raw, encode, text, varint};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
use recant_backend::exec::Outcome as Pisa;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::{self, State};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::park::{Gives, Need, summaries};
use recant_onnx::emit::Layout;
use recant_onnx::tensor::{BOOL, FLOAT, INT8, INT32, INT64};

pub(crate) fn value_info(name: &str, elem: i32, dims: &[i64]) -> Raw {
    let shape_fields: Vec<(u32, Raw)> = dims
        .iter()
        .map(|&d| (1, Raw::B(encode(&Msg(vec![(1, Raw::V(d as u64))])))))
        .collect();
    let shape = Raw::B(encode(&Msg(shape_fields)));
    let tt = Raw::B(encode(&Msg(vec![(1, Raw::V(elem as u64)), (2, shape)])));
    let ty = Raw::B(encode(&Msg(vec![(1, tt)])));
    Raw::B(encode(&Msg(vec![(1, text(name)), (2, ty)])))
}

pub(crate) fn tensor_f32(name: &str, dims: &[i64], vals: &[f32]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(FLOAT as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&Msg(f)))
}

pub(crate) fn tensor_i8(name: &str, dims: &[i64], vals: &[i8]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(INT8 as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().map(|&v| v as u8).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&Msg(f)))
}

pub(crate) fn tensor_i32(name: &str, dims: &[i64], vals: &[i32]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(INT32 as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&Msg(f)))
}

pub(crate) fn tensor_i64(name: &str, dims: &[i64], vals: &[i64]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(INT64 as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&Msg(f)))
}

pub(crate) fn tensor_bool(name: &str, dims: &[i64], vals: &[bool]) -> Raw {
    let mut f: Vec<(u32, Raw)> = dims.iter().map(|&d| (1, Raw::V(d as u64))).collect();
    f.push((2, Raw::V(BOOL as u64)));
    f.push((8, text(name)));
    let raw: Vec<u8> = vals.iter().map(|&v| u8::from(v)).collect();
    f.push((9, Raw::B(raw)));
    Raw::B(encode(&Msg(f)))
}

pub(crate) fn attr_i(name: &str, v: i64) -> Raw {
    Raw::B(encode(&Msg(vec![
        (1, text(name)),
        (3, Raw::V(v as u64)),
        (20, Raw::V(2)),
    ])))
}

pub(crate) fn attr_f(name: &str, v: f32) -> Raw {
    Raw::B(encode(&Msg(vec![
        (1, text(name)),
        (2, Raw::F32(v.to_bits())),
        (20, Raw::V(1)),
    ])))
}

pub(crate) fn attr_ints(name: &str, vals: &[i64]) -> Raw {
    let mut b = Vec::new();
    for &v in vals {
        varint(v as u64, &mut b);
    }
    Raw::B(encode(&Msg(vec![
        (1, text(name)),
        (8, Raw::B(b)),
        (20, Raw::V(7)),
    ])))
}

pub(crate) fn node(op: &str, name: &str, ins: &[&str], outs: &[&str], attrs: Vec<Raw>) -> Raw {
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
    Raw::B(encode(&Msg(f)))
}

pub(crate) fn build_model_opset(
    inputs: Vec<Raw>,
    outputs: Vec<Raw>,
    inits: Vec<Raw>,
    nodes: Vec<Raw>,
    opset_version: u64,
) -> Vec<u8> {
    let mut gf = Vec::new();
    for n in nodes {
        gf.push((1, n));
    }
    gf.push((2, text("recant_graph")));
    for t in inits {
        gf.push((5, t));
    }
    for i in inputs {
        gf.push((11, i));
    }
    for o in outputs {
        gf.push((12, o));
    }
    let opset = Raw::B(encode(&Msg(vec![
        (1, text("")),
        (2, Raw::V(opset_version)),
    ])));
    encode(&Msg(vec![
        (1, Raw::V(8)),
        (7, Raw::B(encode(&Msg(gf)))),
        (8, opset),
    ]))
}

pub(crate) fn build_model(
    inputs: Vec<Raw>,
    outputs: Vec<Raw>,
    inits: Vec<Raw>,
    nodes: Vec<Raw>,
) -> Vec<u8> {
    build_model_opset(inputs, outputs, inits, nodes, 13)
}

pub(crate) fn add_qparams(inits: &mut Vec<Raw>, prefix: &str, scale: f32, zp: i8) {
    inits.push(tensor_f32(&format!("{prefix}_s"), &[], &[scale]));
    inits.push(tensor_i8(&format!("{prefix}_z"), &[], &[zp]));
}

pub(crate) fn add_qdq_pair(
    nodes: &mut Vec<Raw>,
    inits: &mut Vec<Raw>,
    prefix: &str,
    (src, dst): (&str, &str),
    (scale, zp): (f32, i8),
    quantize: bool,
) {
    add_qparams(inits, prefix, scale, zp);
    let s = format!("{prefix}_s");
    let z = format!("{prefix}_z");
    let op = if quantize {
        "QuantizeLinear"
    } else {
        "DequantizeLinear"
    };
    nodes.push(node(op, prefix, &[src, &s, &z], &[dst], vec![]));
}

pub(crate) fn check_zero_burn_module(src: &str, lay: &Layout) -> Module {
    let p = recant_syntax::parse_checked(src).expect("parse_checked");
    let (m, map) = recant_mir::lower::lower_mapped(&p).expect("lower_mapped");
    let c = recant_mir::wf::check(&m).expect("wf::check");
    let ds = recant_mir::park::diagnostics(&c, &map);
    assert!(ds.is_empty(), "park diagnostics: {ds:?}");
    let erased_idx = recant_mir::cost::class("erased_bits").expect("erased_bits");
    let costs = recant_mir::cost::infer(&m);
    let main_cost = costs.main.expect("bounded cost");
    assert_eq!(main_cost.0[erased_idx], 0, "main erased_bits must be 0");
    for blk in m
        .main
        .blocks
        .iter()
        .chain(m.procs.iter().flat_map(|pr| &pr.blocks))
    {
        for instr in &blk.body {
            if let Instr::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } = instr
            {
                panic!("found burn instruction in zero-burn program");
            }
        }
    }
    let (sums, _) = summaries(&c);
    let infer_i = m
        .procs
        .iter()
        .position(|pr| pr.name == "infer")
        .expect("infer proc");
    let s = &sums.call[infer_i];
    for (v, (need, gives)) in s.needs.iter().zip(&s.gives).enumerate() {
        let parked = lay.hidden.contains(&v) || lay.scratch.contains(&v);
        if parked {
            assert_eq!(*need, Need::Is(None), "{} needed live", lay.vars[v]);
            assert_eq!(
                *gives,
                Gives::Is(Some(true)),
                "{} parked NullZero",
                lay.vars[v]
            );
        }
    }
    m
}

fn unparked_for_pisa(src: &str) -> String {
    let at = src.find("\nprocedure infer\n").expect("infer");
    let end = src.find("\nprocedure main\n").expect("main");
    let body = src[at + "\nprocedure infer\n  ".len()..end].trim_end();
    let kept: Vec<&str> = body
        .split(";\n  ")
        .filter(|s| !s.starts_with("parkz "))
        .collect();
    format!(
        "{}\nprocedure infer\n  {}\n\nprocedure main\n  call infer\n",
        &src[..at],
        kept.join(";\n  ")
    )
}

pub(crate) fn verify_rmir_and_pisa(
    src: &str,
    lay: &Layout,
    start: &[u32],
    want_out: &[i32],
    in_place: bool,
    run_pisa: bool,
) -> u64 {
    let md = check_zero_burn_module(src, lay);
    let c = recant_mir::wf::check(&md).expect("wf");
    let state = State::flat(lay.vars.len(), start).expect("state");
    let mut fwd_steps = 0u64;
    let end = interp::run_seen(
        &c,
        Dir::Forward,
        DEFAULT_FUEL,
        DEFAULT_BUDGET,
        state,
        |_| fwd_steps += 1,
    )
    .expect("rmir forward");
    let end_words = end.words();
    let got_out: Vec<i32> = end_words[lay.output.clone()]
        .iter()
        .map(|w| *w as i32)
        .collect();
    assert_eq!(got_out, want_out, "R-MIR forward output mismatch");
    if !in_place {
        assert_eq!(
            end_words[lay.input.clone()],
            start[lay.input.clone()],
            "input modified"
        );
    }
    for v in lay.hidden.clone().chain(lay.scratch.clone()) {
        assert_eq!(end_words[v], 0, "word {} not zero at exit", lay.vars[v]);
    }
    assert_eq!(
        end_words[lay.vars.len()..],
        start[lay.vars.len()..],
        "ROM modified"
    );
    let mut bwd_steps = 0u64;
    let back = interp::run_seen(&c, Dir::Backward, DEFAULT_FUEL, DEFAULT_BUDGET, end, |_| {
        bwd_steps += 1
    })
    .expect("rmir backward");
    assert_eq!(back.words(), start, "R-MIR backward did not restore start");
    assert_eq!(bwd_steps, fwd_steps, "backward step symmetry");
    if run_pisa {
        let rom_len = (start.len() - lay.vars.len()) as u32;
        let parked_n = lay.hidden.len() + lay.scratch.len();
        let pisa_md = if parked_n > recant_backend::regs::MAX_RESIDENT {
            let unp = unparked_for_pisa(src);
            let p = recant_syntax::parse_checked(&unp).expect("unparked parse");
            recant_mir::lower::lower(&p).expect("unparked lower")
        } else {
            md
        };
        let pc = recant_mir::wf::check(&pisa_md).expect("pisa wf");
        let compiled = recant_backend::compile_mem(&pc, rom_len).expect("PISA-T compile");
        let (mut pf, mut pb) = (0u64, 0u64);
        let fwd_out = compiled.run_seen(compiled.load(start, EmuDir::Forward), 50_000_000, |_| {
            pf += 1
        });
        assert_eq!(fwd_out, Pisa::Done(end_words.clone()), "PISA-T forward");
        let bwd_out = compiled.run_seen(
            compiled.load(&end_words, EmuDir::Backward),
            50_000_000,
            |_| pb += 1,
        );
        assert_eq!(bwd_out, Pisa::Done(start.to_vec()), "PISA-T backward");
        assert!(pf > 0 && pb > 0);
    }
    fwd_steps
}
