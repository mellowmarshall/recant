use super::{INT8, Raw, decode, encode, stack};
use crate::transformer_fixture::INPUT;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir;
use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_mir::ir::{BinOp, Expr, Instr, MemOp, Module, UpdateOp};
use recant_mir::{cost, lower, wf};
use recant_onnx::{proto, rev_transformer, spatial_emit};

fn weighted_stack(mut next: impl FnMut() -> i8) -> Vec<u8> {
    let mut model = decode(&stack(2, INT8));
    model.edit(
        7,
        |_| true,
        |graph| {
            for (field, raw) in &mut graph.0 {
                let (5, Raw::B(bytes)) = (*field, raw) else {
                    continue;
                };
                let mut tensor = decode(bytes);
                if tensor.get(2) == Some(&Raw::V(INT8 as u64)) && tensor.get(1).is_some() {
                    let Some(Raw::B(data)) = tensor.get(9) else {
                        panic!()
                    };
                    tensor.set(9, Raw::B(data.iter().map(|_| next() as u8).collect()));
                    *bytes = encode(&tensor);
                }
            }
        },
    );
    encode(&model)
}

fn signed_byte(seed: &mut u32) -> i8 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*seed >> 24) as u8 ^ 128) as i8
}

fn check_projections(m: &Module, spatial: bool) {
    let mut macs = 0;
    let mut projections = 0;
    for proc in &m.procs {
        let name = &proc.name;
        if !spatial && name.contains("_mac_") {
            macs += 1;
            let [block] = proc.blocks.as_slice() else {
                panic!("{name}")
            };
            let Some((
                Instr::Mem {
                    op: MemOp::Xor,
                    addr: Expr::Lit(_),
                    ..
                },
                taps,
            )) = block.body.split_first()
            else {
                panic!("missing bias in {name}")
            };
            assert!(
                taps.iter().all(|i| matches!(
                    i,
                    Instr::Update {
                        op: UpdateOp::Add | UpdateOp::Sub,
                        e: Expr::Val(_),
                        ..
                    }
                )),
                "{name}"
            );
        } else if name.ends_with("_proj") || name.contains("::project") {
            projections += 1;
            for i in proc.blocks.iter().flat_map(|b| &b.body) {
                if let Instr::Update { e, .. } | Instr::Mem { addr: e, .. } = i {
                    assert!(!e.any_bin(|op| op == BinOp::Mul), "{name}: {i:?}");
                }
            }
        }
    }
    assert_eq!((macs, projections), if spatial { (0, 8) } else { (92, 12) });
}

#[test]
fn ternary_projections_are_multiplier_free_and_restore_the_full_store() {
    let mut seed = 36;
    let bytes = weighted_stack(|| {
        let w = signed_byte(&mut seed);
        if w.unsigned_abs() > 42 { w.signum() } else { 0 }
    });
    let net = rev_transformer::parse(&proto::model(&bytes).unwrap()).unwrap();
    let p = rev_transformer::import(&bytes).unwrap();
    assert_eq!(p.net, net);
    assert_eq!((net.blocks.len(), net.tokens, net.width), (2, 2, 4));
    for block in &net.blocks {
        let a = &block.attention;
        assert_eq!(a.num_heads, 2);
        for l in a.qkv.iter().chain([&a.wo]).chain(&block.ffn) {
            assert_eq!(l.zw, 0);
            assert!(l.w.iter().all(|w| (-1..=1).contains(w)));
            assert!(l.w.contains(&1) && l.w.contains(&-1) && l.w.contains(&0));
        }
    }
    let m = lower::lower(&recant_syntax::parse_checked(&p.source).unwrap()).unwrap();
    let report = audit(&m);
    assert_eq!(report.classification, ChargeClassification::ZeroBurn);
    assert_eq!(
        cost::infer(&m).main.unwrap().0[cost::class("erased_bits").unwrap()],
        0
    );
    check_projections(&m, false);
    let code =
        recant_backend::compile_mem(&wf::check(&m).unwrap(), p.rom.words.len() as u32).unwrap();
    let run = |s: &[u32], dir| match code.run(code.load(s, dir), 50_000_000) {
        Outcome::Done(words) => words,
        other => panic!("emulator stopped: {other:?}"),
    };
    let spatial = spatial_emit::emit_transformer(&net, spatial_emit::Config::default()).unwrap();
    let parsed = recant_syntax::contracts::parse(spatial.source()).unwrap();
    assert_eq!(parsed.edition, "2028");
    assert_eq!(lower::lower(&parsed.program).unwrap(), *spatial.module());
    check_projections(spatial.module(), true);
    let random = (0..8).map(|_| std::array::from_fn(|_| i32::from(signed_byte(&mut seed))));
    for x in [INPUT, [-128; 16], [127; 16], [0; 16]]
        .into_iter()
        .chain(random)
    {
        let y = rev_transformer::forward(&net, &x);
        assert_eq!(rev_transformer::inverse(&net, &y), x);
        let start = p.layout.store(&x, &p.rom);
        let end = run(&start, Dir::Forward);
        assert_eq!(end, p.layout.store(&y, &p.rom));
        assert_eq!(run(&end, Dir::Backward), start);
        let result = spatial.verify(&x).unwrap();
        assert_eq!(result.output, y);
        assert_eq!(result.backward, spatial_emit::Backward::Restored);
    }
}

fn check_shift_add_projections(m: &Module, spatial: bool) {
    use recant_mir::ir::ShiftOp;

    let mut macs = 0usize;
    let mut projections = 0usize;
    let mut shifts = 0usize;
    let mut shift_amounts = std::collections::BTreeSet::new();
    for proc in &m.procs {
        let name = &proc.name;
        if !spatial && name.contains("_mac_") {
            macs += 1;
            let [block] = proc.blocks.as_slice() else {
                panic!("{name}")
            };
            let Some((
                Instr::Mem {
                    op: MemOp::Xor,
                    addr: Expr::Lit(_),
                    ..
                },
                taps,
            )) = block.body.split_first()
            else {
                panic!("missing bias in {name}")
            };
            for instr in taps {
                match instr {
                    Instr::Update {
                        op: UpdateOp::Add | UpdateOp::Sub,
                        e: Expr::Val(_),
                        ..
                    } => {}
                    Instr::Update {
                        op: UpdateOp::Add | UpdateOp::Sub,
                        e: Expr::Shift(ShiftOp::Left, inner, k),
                        ..
                    } if matches!(&**inner, Expr::Val(_)) && (1..=31).contains(k) => {
                        shifts += 1;
                        shift_amounts.insert(*k);
                    }
                    other => panic!("unexpected tap in {name}: {other:?}"),
                }
            }
        } else if name.ends_with("_proj") || name.contains("::project") {
            projections += 1;
            for instr in proc.blocks.iter().flat_map(|b| &b.body) {
                if let Instr::Update { e, .. } | Instr::Mem { addr: e, .. } = instr {
                    assert!(!e.any_bin(|op| op == BinOp::Mul), "{name}: {instr:?}");
                    if let Expr::Shift(ShiftOp::Left, _, k) = e {
                        shifts += 1;
                        shift_amounts.insert(*k);
                    }
                }
            }
        }
    }
    assert_eq!((macs, projections), if spatial { (0, 8) } else { (92, 12) });
    assert!(shifts > 0, "expected shifted power-of-two taps");
    assert!(
        shift_amounts.contains(&1) && shift_amounts.contains(&2),
        "expected shift amounts 1 and 2, got {shift_amounts:?}"
    );
}

#[test]
fn w2a8_shift_add_projections_are_multiplier_free_and_restore_the_full_store() {
    let palette = [-4i8, -2, -1, 0, 1, 2, 4];
    let mut seed = 72u32;
    let bytes = weighted_stack(|| palette[(signed_byte(&mut seed) as u8 as usize) % palette.len()]);
    let net = rev_transformer::parse(&proto::model(&bytes).unwrap()).unwrap();
    let p = rev_transformer::import(&bytes).unwrap();
    assert_eq!(p.net, net);
    assert_eq!((net.blocks.len(), net.tokens, net.width), (2, 2, 4));
    for block in &net.blocks {
        let a = &block.attention;
        assert_eq!(a.num_heads, 2);
        for l in a.qkv.iter().chain([&a.wo]).chain(&block.ffn) {
            assert_eq!(l.zw, 0);
            assert!(
                l.w.iter()
                    .all(|&w| w == 0 || w.unsigned_abs().is_power_of_two())
            );
        }
    }
    let m = lower::lower(&recant_syntax::parse_checked(&p.source).unwrap()).unwrap();
    let report = audit(&m);
    assert_eq!(report.classification, ChargeClassification::ZeroBurn);
    assert_eq!(
        cost::infer(&m).main.unwrap().0[cost::class("erased_bits").unwrap()],
        0
    );
    check_shift_add_projections(&m, false);
    let code =
        recant_backend::compile_mem(&wf::check(&m).unwrap(), p.rom.words.len() as u32).unwrap();
    let run = |s: &[u32], dir| match code.run(code.load(s, dir), 50_000_000) {
        Outcome::Done(words) => words,
        other => panic!("emulator stopped: {other:?}"),
    };
    let spatial = spatial_emit::emit_transformer(&net, spatial_emit::Config::default()).unwrap();
    let parsed = recant_syntax::contracts::parse(spatial.source()).unwrap();
    assert_eq!(parsed.edition, "2028");
    assert_eq!(lower::lower(&parsed.program).unwrap(), *spatial.module());
    check_shift_add_projections(spatial.module(), true);
    let random = (0..8).map(|_| std::array::from_fn(|_| i32::from(signed_byte(&mut seed))));
    for x in [INPUT, [-128; 16], [127; 16], [0; 16]]
        .into_iter()
        .chain(random)
    {
        let y = rev_transformer::forward(&net, &x);
        assert_eq!(rev_transformer::inverse(&net, &y), x);
        let start = p.layout.store(&x, &p.rom);
        let end = run(&start, Dir::Forward);
        assert_eq!(end, p.layout.store(&y, &p.rom));
        assert_eq!(run(&end, Dir::Backward), start);
        let result = spatial.verify(&x).unwrap();
        assert_eq!(result.output, y);
        assert_eq!(result.backward, spatial_emit::Backward::Restored);
    }
}
