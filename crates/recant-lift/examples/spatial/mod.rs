//! Shared workloads for the report and integration tests.

#[path = "../../../recant-lift-kernels/src/outputs.rs"]
pub mod outputs;
pub mod stages;

use recant_backend::spatial::{SpatialRun, lower_spatial_to_pisa, run_lowered_roundtrip};
use recant_emu::machine::Machine;
use recant_lift::llvm::{RUSTC_FLAGS, RUSTC_TARGET};
use recant_lift::spatial::{
    Frontend, LiftReport, LiftedPipeline, Pipeline, Port, SpatialEdge, SpatialStage, Witness,
    lift_pipeline,
};
use recant_mir::spatial::{LinkKind, SchedulePolicy};
use recant_mir::target::TargetArch;
use std::process::Command;

const SPLIT: &str = include_str!("../../../recant-lift-kernels/ir32/outputs.ll");
const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");

/// Read the same optimized IR as the scalar lift suite.
pub fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let output = Command::new("rustc")
            .args([
                "--crate-type=lib",
                "--crate-name",
                "stages",
                "--emit=llvm-ir",
            ])
            .args(RUSTC_FLAGS)
            .args(["--target", RUSTC_TARGET, "-o", "-"])
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/examples/spatial/stages.rs"
            ))
            .output()
            .expect("compile stage functions");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    })
}

/// Call the native implementation of the named LLVM function.
pub fn native(name: &str, args: &[u32]) -> Option<Vec<u32>> {
    Some(match (name, args) {
        ("stages::advance", &[x]) => vec![stages::advance(x)],
        ("stages::mix", &[x]) => vec![stages::mix(x)],
        ("stages::center", &[x]) => vec![stages::center(x)],
        ("stages::quantize", &[x]) => vec![stages::quantize(x).into()],
        ("stages::expand", &[x]) => vec![stages::expand(x.try_into().ok()?)],
        ("stages::offset", &[x]) => vec![stages::offset(x.try_into().ok()?).into()],
        ("stages::pair", &[a, b]) => vec![stages::pair(a.try_into().ok()?, b.try_into().ok()?)],
        ("stages::join", &[a, b]) => vec![stages::join(a, b)],
        ("outputs::drop_bits", &[a, b]) => {
            let (x, y) = outputs::drop_bits(a, b);
            vec![x, y]
        }
        ("suite::bits::gray_encode", &[x]) => vec![recant_lift_suite::bits::gray_encode(x)],
        _ => return None,
    })
}

type Stage = SpatialStage<'static>;
type Edge = SpatialEdge<'static>;

fn stage(
    name: &'static str,
    function: &'static str,
    firings: usize,
    inputs: Vec<Port<'static>>,
    outputs: Vec<Port<'static>>,
) -> Stage {
    let (ir, arch) = match function {
        "outputs::drop_bits" => (SPLIT, TargetArch::Adiabatic2Lal),
        "suite::bits::gray_encode" => (SUITE, TargetArch::OpticalMzi),
        "stages::pair" => (ir(), TargetArch::NativeHost),
        _ => (ir(), TargetArch::PisaT),
    };
    Stage {
        name,
        function,
        ir,
        arch,
        frontend: Frontend::Rust,
        firings,
        inputs,
        outputs,
    }
}

fn edge(
    name: &'static str,
    source: &'static str,
    sink: &'static str,
    bits: u16,
    capacity: usize,
    link: LinkKind,
) -> Edge {
    Edge {
        name,
        source,
        sink,
        bits,
        capacity,
        link,
    }
}

/// One batch of external words and the matching network.
pub struct Case {
    /// File stem for the canonical source.
    pub name: &'static str,
    /// Pipeline before lifting.
    pub spec: Pipeline<'static>,
    /// External inputs in interface order.
    pub args: Vec<u32>,
}

/// Four connected graphs covering all media, input widths and clock profiles.
pub fn cases() -> [Case; 4] {
    use LinkKind::*;
    use Port::{External as E, Stream as S};
    [
        Case {
            name: "arx",
            args: vec![0, u32::MAX, 0x1234_5678],
            spec: Pipeline {
                stages: vec![
                    stage("Advance", "stages::advance", 3, vec![E], vec![S("words")]),
                    stage("Mix", "stages::mix", 3, vec![S("words")], vec![E]),
                ],
                edges: vec![edge("words", "Advance", "Mix", 32, 1, SyncWire)],
            },
        },
        Case {
            name: "quantize",
            args: vec![0, 0x8abc_def0, u32::MAX],
            spec: Pipeline {
                stages: vec![
                    stage("Center", "stages::center", 3, vec![E], vec![S("signed")]),
                    stage(
                        "Quantize",
                        "stages::quantize",
                        3,
                        vec![S("signed")],
                        vec![S("codes")],
                    ),
                    stage("Expand", "stages::expand", 3, vec![S("codes")], vec![E]),
                ],
                edges: vec![
                    edge("signed", "Center", "Quantize", 32, 2, HybridBond),
                    edge("codes", "Quantize", "Expand", 8, 1, SerDes),
                ],
            },
        },
        Case {
            name: "diamond",
            args: vec![0x7654_3210, 0xfedc_ba98],
            spec: Pipeline {
                stages: vec![
                    stage(
                        "Split",
                        "outputs::drop_bits",
                        1,
                        vec![E, E],
                        vec![S("left"), S("right")],
                    ),
                    stage(
                        "Rotate",
                        "stages::advance",
                        1,
                        vec![S("left")],
                        vec![S("rotated")],
                    ),
                    stage(
                        "Gray",
                        "suite::bits::gray_encode",
                        1,
                        vec![S("right")],
                        vec![S("gray")],
                    ),
                    stage(
                        "Join",
                        "stages::join",
                        1,
                        vec![S("rotated"), S("gray")],
                        vec![E],
                    ),
                ],
                edges: vec![
                    edge("left", "Split", "Rotate", 32, 1, SyncWire),
                    edge("right", "Split", "Gray", 32, 1, OpticalWdm),
                    edge("rotated", "Rotate", "Join", 32, 1, HybridBond),
                    edge("gray", "Gray", "Join", 32, 1, SerDes),
                ],
            },
        },
        Case {
            name: "burst",
            args: vec![0, 65535, 0x55aa, 0x8321],
            spec: Pipeline {
                stages: vec![
                    stage("Offset", "stages::offset", 4, vec![E], vec![S("samples")]),
                    stage(
                        "Pair",
                        "stages::pair",
                        2,
                        vec![S("samples"), S("samples")],
                        vec![S("pairs")],
                    ),
                    stage("Fold", "stages::mix", 2, vec![S("pairs")], vec![E]),
                ],
                edges: vec![
                    edge("samples", "Offset", "Pair", 16, 1, SerDes),
                    edge("pairs", "Pair", "Fold", 32, 2, SyncWire),
                ],
            },
        },
    ]
}

/// Cross-check the emulator's entire entry image independently of projection.
pub fn replay(lift: &LiftedPipeline, witness: &Witness) -> SpatialRun {
    let binary = lower_spatial_to_pisa(lift.program(), SchedulePolicy::RoundRobin).unwrap();
    let run = run_lowered_roundtrip(&binary, &witness.initial).unwrap();
    let mut entry = Machine::new(binary.words.clone(), 32, binary.memory().words);
    for (id, range) in &binary.memory().regions {
        entry.mem[range.clone()].copy_from_slice(&witness.initial.registers[id]);
    }
    assert_eq!(run.execution, witness.forward);
    assert_eq!(run.machine.regs, [0; 32]);
    assert_eq!(run.machine.park, [0; 32]);
    assert_eq!(run.restored.as_ref(), Some(&entry));
    assert_eq!(run.forward_steps, run.backward_steps);
    run
}

impl Case {
    /// Execute this batch on the native, scalar, spatial and PISA-T paths.
    pub fn run(&self) -> (LiftReport, LiftedPipeline, Witness) {
        let lift = lift_pipeline(&self.spec).unwrap();
        let witness = lift.verify(&self.args, native).unwrap();
        let run = replay(&lift, &witness);
        let report = LiftReport::checked(
            self.name,
            &lift,
            &witness,
            &run.execution,
            run.forward_steps,
            run.backward_steps,
        )
        .unwrap();
        (report, lift, witness)
    }
}
