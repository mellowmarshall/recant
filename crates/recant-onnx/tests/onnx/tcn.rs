//! Core R-MIR, PISA-T (`recant-emu`), Bennett schedule, causality, and
//! sliding-window streaming parity tests for the dilated TCN stream classifier.

mod onnx_refusal;
mod parity;
mod parked;
mod refusal;
mod roofline;
mod stream_refusal;
mod watcher;

use crate::baby_jev::{baby_jev_labels, baby_jev_spec, qp};
use recant_backend::Compiled;
use recant_backend::exec::Outcome as Pisa;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::{FlagOp, Instr};
use recant_mir::park::{Gives, Need, summaries};
use recant_onnx::emit_tcn::{TcnProgram, lower_tcn};
use recant_onnx::tcn::{
    TcnError, TcnHead, TcnHeadRequant, TcnLayer, TcnPool, TcnPoolKind, TcnPoolRequant, TcnRequant,
    TcnStreamSpec, eval_tcn_reference,
};
use recant_onnx::tcn_stream::{TcnExecutor, TcnStreamRunner};

const EMU_STEP_LIMIT: u64 = 50_000_000;

pub(crate) struct PisaEmuTcnExecutor {
    compiled: Compiled,
}

impl PisaEmuTcnExecutor {
    pub(crate) fn new(program: &TcnProgram) -> Self {
        let md = program.lowered_module().expect("lowered R-MIR module");
        let checked = recant_mir::wf::check(&md).expect("R-MIR wf::check");
        let compiled = recant_backend::compile_mem(&checked, program.rom.words.len() as u32)
            .expect("PISA-T compile_mem");
        Self { compiled }
    }

    fn run_dir(&self, words: &[u32], dir: EmuDir) -> Result<(Vec<u32>, u64), TcnError> {
        let mut steps = 0u64;
        match self
            .compiled
            .run_seen(self.compiled.load(words, dir), EMU_STEP_LIMIT, |_| {
                steps += 1;
            }) {
            Pisa::Done(out) => Ok((out, steps)),
            other => Err(TcnError::Execution(format!(
                "recant-emu stopped ({dir:?}): {other:?}"
            ))),
        }
    }
}

impl TcnExecutor for PisaEmuTcnExecutor {
    fn run_forward(&mut self, start: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        self.run_dir(start, EmuDir::Forward)
    }

    fn run_backward(&mut self, end: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        self.run_dir(end, EmuDir::Backward)
    }
}

#[test]
fn tcn_baby_jev_lowering_zero_burn_and_bennett_structure() {
    let spec = baby_jev_spec();
    let prog = lower_tcn(&spec).expect("lower_tcn");
    assert_eq!(prog.static_burn_ops, 0);
    assert_eq!(prog.static_erased_bits, 0);
    assert_eq!(prog.geometry.receptive_field, 9);
    assert_eq!(prog.geometry.input_horizon_bits, 16);
    assert_eq!(prog.geometry.output_horizon_bits, 3);
    assert!(prog.source.contains("\nprocedure tcn_forward_logits\n"));
    assert!(prog.source.contains("\nprocedure tcn_argmax_copy\n"));
    assert!(
        prog.source.contains(
            "call tcn_forward_logits;\n  call tcn_argmax_copy;\n  uncall tcn_forward_logits;"
        ),
        "infer must follow Bennett compute-copy-uncompute schedule"
    );
    let md = prog.lowered_module().expect("lowered R-MIR");
    let checked = recant_mir::wf::check(&md).expect("wf::check");
    let cost = recant_mir::cost::infer(&md).main.expect("bounded cost");
    let erased_idx = recant_mir::cost::class("erased_bits").expect("erased_bits");
    assert_eq!(cost.0[erased_idx], 0);
    for blk in md
        .main
        .blocks
        .iter()
        .chain(md.procs.iter().flat_map(|p| &p.blocks))
    {
        for instr in &blk.body {
            assert!(!matches!(
                instr,
                Instr::Flag {
                    op: FlagOp::Burn | FlagOp::Unburn,
                    ..
                }
            ));
        }
    }
    let (sums, _) = summaries(&checked);
    let infer_idx = md
        .procs
        .iter()
        .position(|p| p.name == "infer")
        .expect("infer proc");
    let infer_sum = &sums.call[infer_idx];
    for v in prog.layout.scratch.clone() {
        assert_eq!(infer_sum.needs[v], Need::Is(None));
        assert_eq!(infer_sum.gives[v], Gives::Is(Some(true)));
    }
}

#[test]
fn tcn_baby_jev_streaming_parity_rmir_and_recant_emu() {
    let spec = baby_jev_spec();
    let stream: Vec<Vec<i8>> = vec![
        vec![40, -30],
        vec![-60, 55],
        vec![90, 20],
        vec![-110, -80],
        vec![120, -40],
        vec![-25, 115],
        vec![75, 75],
        vec![-95, 10],
        vec![15, -120],
        vec![127, 127],
        vec![-128, -128],
        vec![5, -5],
    ];
    let mut rmir_runner = TcnStreamRunner::new(&spec).expect("rmir runner");
    let rmir_report = rmir_runner.run_stream(&stream).expect("rmir stream");

    let mut emu_runner = TcnStreamRunner::new(&spec).expect("emu runner");
    let mut emu_exec = PisaEmuTcnExecutor::new(emu_runner.program());
    let emu_report = emu_runner
        .run_stream_with(&stream, &mut emu_exec)
        .expect("recant-emu stream");

    assert_eq!(rmir_report.steps.len(), stream.len());
    assert_eq!(emu_report.steps.len(), stream.len());
    assert_eq!(emu_report.residual_garbage_cells, 0);
    assert_eq!(emu_report.burn_ops, 0);
    assert_eq!(emu_report.static_erased_bits, 0);
    assert_eq!(emu_report.input_horizon_bits, 16);
    assert_eq!(emu_report.output_horizon_bits, 3);
    assert_eq!(emu_report.total_erasure_bits_per_step, 19);
    assert!(emu_report.erasure_reduction_ratio > 10.0);
    assert!(emu_report.all_parity_verified);
    assert!(emu_report.all_scratch_zero_verified);
    assert!(emu_report.all_reverse_roundtrip_verified);
    assert_eq!(emu_report.steps[8].evicted_frame, stream[0]);
    assert_eq!(emu_report.steps[11].evicted_frame, stream[3]);

    let mut distinct_classes = std::collections::HashSet::new();
    for (rs, es) in rmir_report.steps.iter().zip(&emu_report.steps) {
        assert_eq!(rs.predicted_class_id, es.predicted_class_id);
        assert_eq!(rs.predicted_label, es.predicted_label);
        assert_eq!(rs.reference_logits, es.reference_logits);
        assert_eq!(rs.evicted_frame, es.evicted_frame);
        assert!(es.scratch_zero_verified);
        assert!(es.reverse_roundtrip_verified);
        assert!(es.forward_steps > 0 && es.backward_steps > 0);
        distinct_classes.insert(es.predicted_class_id);
    }
    assert!(
        distinct_classes.len() >= 2,
        "stream should trigger multiple output classes, got {distinct_classes:?}"
    );
}

#[test]
fn tcn_causal_invariance_and_dilation_tap_alignment() {
    let q = qp(1.0, 0);
    let layer = TcnLayer::causal(
        1,
        1,
        2,
        4,
        vec![3, 1],
        vec![0],
        TcnRequant::StepTable {
            input: q,
            weight: q,
            output: q,
        },
        false,
        false,
    );
    let spec = TcnStreamSpec {
        name: "dilation_probe".to_string(),
        window_len: 8,
        in_channels: 1,
        layers: vec![layer],
        pool: TcnPool {
            kind: TcnPoolKind::GlobalSum,
            requant: TcnPoolRequant::QParams {
                input: q,
                output: q,
            },
        },
        head: TcnHead {
            in_channels: 1,
            num_classes: 2,
            weights: vec![1, -1],
            biases: vec![0, 0],
            requant: TcnHeadRequant::Exact {
                input_zero: 0,
                weight_zero: 0,
            },
        },
        class_labels: vec!["NEG".into(), "POS".into()],
    };
    let base = vec![0i8, 0, 0, 5, 0, 0, 0, 2];
    let out_base = eval_tcn_reference(&spec, &base).expect("base eval");
    assert_eq!(out_base.layer_outputs[0][7], 3 * 5 + 2);
    assert_eq!(out_base.layer_outputs[0][3], 5);

    let mut future_mutated = base.clone();
    future_mutated[7] = -40;
    let out_future = eval_tcn_reference(&spec, &future_mutated).expect("future eval");
    assert_eq!(
        out_base.layer_outputs[0][..7],
        out_future.layer_outputs[0][..7],
        "mutating t=7 must never change earlier causal outputs 0..7"
    );
    assert_ne!(out_base.layer_outputs[0][7], out_future.layer_outputs[0][7]);

    let mut off_stride = base.clone();
    off_stride[4] = 9;
    let out_off = eval_tcn_reference(&spec, &off_stride).expect("off-stride eval");
    assert_eq!(
        out_base.layer_outputs[0][7], out_off.layer_outputs[0][7],
        "t=4 is not in dilation-4 kernel taps for t=7"
    );
}

#[test]
fn tcn_unit_and_pow2_weights_lower_with_zero_mul_and_zero_weight_mxor() {
    use recant_mir::ir::{BinOp, Expr, MemOp, ShiftOp, UpdateOp};
    use recant_onnx::spatial_emit::{Backward, Config, emit_tcn};

    // Folded weights (w - weight_zero) cover {-4, -2, -1, 0, +1, +2, +4}.
    let spec = TcnStreamSpec {
        name: "tcn_pow2_shift_add".to_string(),
        window_len: 4,
        in_channels: 2,
        layers: vec![
            TcnLayer::causal(
                2,
                2,
                2,
                1,
                vec![-3, 1, 2, 3, -1, 0, 5, 1],
                vec![3, -5],
                TcnRequant::Shift {
                    input_zero: -2,
                    weight_zero: 1,
                    output_zero: 0,
                    shift: 1,
                },
                true,
                false,
            ),
            TcnLayer::causal(
                2,
                2,
                2,
                2,
                vec![4, -2, 0, 1, -4, 2, -1, 0],
                vec![-1, 4],
                TcnRequant::Shift {
                    input_zero: 0,
                    weight_zero: 0,
                    output_zero: 0,
                    shift: 1,
                },
                false,
                false,
            ),
        ],
        pool: TcnPool {
            kind: TcnPoolKind::GlobalSum,
            requant: TcnPoolRequant::Shift {
                input_zero: 0,
                output_zero: 0,
                shift: 1,
            },
        },
        head: TcnHead {
            in_channels: 2,
            num_classes: 3,
            weights: vec![1, -1, 2, -2, 4, 0],
            biases: vec![2, -1, 0],
            requant: TcnHeadRequant::Exact {
                input_zero: 0,
                weight_zero: 0,
            },
        },
        class_labels: vec!["C0".into(), "C1".into(), "C2".into()],
    };

    let prog = lower_tcn(&spec).expect("lower_tcn");
    assert_eq!(prog.static_burn_ops, 0);
    assert_eq!(prog.static_erased_bits, 0);
    let md = prog.lowered_module().expect("lowered R-MIR");
    let mut mac_procs = 0usize;
    let mut unit_taps = 0usize;
    let mut shift_taps = 0usize;
    let mut proj_muls = 0usize;
    let mut weight_mxors = 0usize;
    for proc in &md.procs {
        if !(proc.name.starts_with("tcn_mac_") || proc.name.starts_with("tcn_head_mac_")) {
            continue;
        }
        mac_procs += 1;
        let [block] = proc.blocks.as_slice() else {
            panic!("{}", proc.name);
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
            panic!("missing bias MXOR in {}", proc.name);
        };
        for instr in taps {
            match instr {
                Instr::Mem { op: MemOp::Xor, .. } => weight_mxors += 1,
                Instr::Update {
                    op: UpdateOp::Add | UpdateOp::Sub,
                    e: Expr::Val(_),
                    ..
                } => unit_taps += 1,
                Instr::Update {
                    op: UpdateOp::Add | UpdateOp::Sub,
                    e: Expr::Shift(ShiftOp::Left, inner, k),
                    ..
                } if matches!(&**inner, Expr::Val(_)) && (1..=31).contains(k) => {
                    shift_taps += 1;
                }
                Instr::Update { e, .. } if e.any_bin(|op| op == BinOp::Mul) => {
                    proj_muls += 1;
                }
                other => panic!("unexpected tap instruction in {}: {other:?}", proc.name),
            }
        }
    }
    assert!(mac_procs > 0);
    assert!(unit_taps > 0 && shift_taps > 0);
    assert_eq!(proj_muls, 0, "expected 0 lowered R-MIR Mul instructions");
    assert_eq!(weight_mxors, 0, "expected 0 weight-ROM MXOR instructions");

    let stream = vec![vec![12, -7], vec![-25, 18], vec![31, -4], vec![-9, 22]];
    let mut runner = TcnStreamRunner::from_program(prog, -2);
    let mut emu = PisaEmuTcnExecutor::new(runner.program());
    let rep = runner
        .run_stream_with(&stream, &mut emu)
        .expect("emu stream");
    assert!(rep.all_parity_verified);
    assert!(rep.all_scratch_zero_verified);
    assert!(rep.all_reverse_roundtrip_verified);

    let spatial = emit_tcn(&spec, Config::default()).expect("spatial emit_tcn");
    let mut spatial_muls = 0usize;
    let mut spatial_shifts = 0usize;
    for proc in &spatial.module().procs {
        if proc.name.ends_with("::convolve") || proc.name == "EnumWatcher::predict" {
            for instr in proc.blocks.iter().flat_map(|b| &b.body) {
                if let Instr::Update { e, .. } = instr {
                    if e.any_bin(|op| op == BinOp::Mul) {
                        spatial_muls += 1;
                    }
                    if matches!(e, Expr::Shift(ShiftOp::Left, _, _)) {
                        spatial_shifts += 1;
                    }
                }
            }
        }
    }
    assert_eq!(spatial_muls, 0, "expected 0 spatial TCN Mul instructions");
    assert!(spatial_shifts > 0);
    let win = [12, -25, 31, -9, -7, 18, -4, 22];
    let sv = spatial.verify(&win).expect("spatial verify");
    let reference = eval_tcn_reference(&spec, &win.map(|v| v as i8)).expect("ref");
    assert_eq!(sv.output, [reference.predicted_class as i32]);
    assert_eq!(sv.backward, Backward::Restored);
}
