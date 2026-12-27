use super::{DagEdge, DagKernel, DagLiftError as Error, DagNode, DagPipelineSpec};
use crate::llvm::{RUSTC_FLAGS, RUSTC_TARGET};
use recant_mir::spatial::LinkKind::{self, HybridBond, OpticalWdm, SerDes, SyncWire};
use recant_mir::target::TargetArch::{self, Adiabatic2Lal, NativeHost, OpticalMzi, PisaT};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

#[doc = "Compile the report kernels with the scalar suite's LLVM flags and target."]
pub fn kernel_ir() -> Result<String, Error> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "recant-streams-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let fail = |e: std::io::Error| Error::Compiler(e.to_string());
    fs::create_dir(&dir).map_err(fail)?;
    let result = compile(&dir.join("streams.ll"));
    fs::remove_dir_all(&dir).map_err(fail)?;
    result.map_err(fail)
}

fn compile(path: &Path) -> std::io::Result<String> {
    let mut child = Command::new("rustc")
        .args([
            "--crate-type=lib",
            "--crate-name",
            "streams",
            "--emit=llvm-ir",
        ])
        .args(RUSTC_FLAGS)
        .args(["--target", RUSTC_TARGET, "-o"])
        .arg(path)
        .arg("-")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .expect("piped input")
        .write_all(include_bytes!("kernels.rs"));
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    written?;
    fs::read_to_string(path)
}

#[doc = "A canonical graph and its input image."]
pub struct DagCase<'a> {
    #[doc = "Stable report and source file stem."]
    pub name: &'static str,
    #[doc = "Network to lift."]
    pub spec: DagPipelineSpec<'a>,
    #[doc = "External input words."]
    pub args: Vec<u32>,
}

fn edge(
    id: &'static str,
    from: &'static str,
    to: &'static str,
    sink_port: usize,
    link: LinkKind,
    rates: (usize, usize),
) -> DagEdge<'static> {
    DagEdge {
        id,
        from,
        to,
        source_port: 0,
        sink_port,
        link,
        capacity: rates.0.max(rates.1),
        produce_rate: rates.0,
        consume_rate: rates.1,
        commit_horizon: false,
    }
}

#[doc = "Five workloads using the real module returned by kernel_ir."]
pub fn canonical_cases(ir: &str) -> [DagCase<'_>; 5] {
    let node = |name: &'static str, function: &'static str, arch: TargetArch, firings| DagNode {
        name,
        arch,
        firings,
        kernel: DagKernel::Llvm { ir, function },
    };
    let diamond = DagPipelineSpec {
        nodes: vec![
            node("Split", "streams::advance", PisaT, 2),
            node("Left", "streams::fold", Adiabatic2Lal, 2),
            node("Right", "streams::center", OpticalMzi, 2),
            node("Join", "streams::join", NativeHost, 2),
        ],
        edges: vec![
            edge("left", "Split", "Left", 0, SyncWire, (1, 1)),
            edge("right", "Split", "Right", 0, HybridBond, (1, 1)),
            edge("folded", "Left", "Join", 0, HybridBond, (1, 1)),
            edge("centered", "Right", "Join", 1, SyncWire, (1, 1)),
        ],
    };
    let mut commit = diamond.clone();
    commit.nodes.push(DagNode {
        name: "Port",
        arch: NativeHost,
        firings: 2,
        kernel: DagKernel::Commit,
    });
    commit.edges.push(DagEdge {
        commit_horizon: true,
        ..edge("result", "Join", "Port", 0, SerDes, (1, 1))
    });
    let seeds = vec![0x1234_5678, u32::MAX];
    [
        DagCase {
            name: "diamond_split_join",
            spec: diamond,
            args: seeds.clone(),
        },
        DagCase {
            name: "wide_fanout_fanin",
            args: vec![0, 0x89ab_cdef, u32::MAX],
            spec: DagPipelineSpec {
                nodes: vec![
                    node("Split", "streams::center", PisaT, 3),
                    node("First", "streams::advance", Adiabatic2Lal, 3),
                    node("Second", "streams::fold", NativeHost, 3),
                    node("Third", "streams::center", OpticalMzi, 3),
                    node("Merge", "streams::merge", PisaT, 3),
                ],
                edges: vec![
                    edge("one", "Split", "First", 0, SyncWire, (1, 1)),
                    edge("two", "Split", "Second", 0, SerDes, (1, 1)),
                    edge("three", "Split", "Third", 0, OpticalWdm, (1, 1)),
                    edge("a", "First", "Merge", 0, SerDes, (1, 1)),
                    edge("b", "Second", "Merge", 1, OpticalWdm, (1, 1)),
                    edge("c", "Third", "Merge", 2, SyncWire, (1, 1)),
                ],
            },
        },
        DagCase {
            name: "multirate_decimate_4to1",
            args: vec![0x89ab_cdef, 0xffff_fff0],
            spec: DagPipelineSpec {
                nodes: vec![
                    node("Burst", "streams::burst", PisaT, 2),
                    node("Sample", "streams::advance", Adiabatic2Lal, 8),
                    node("Decimate", "streams::decimate", OpticalMzi, 2),
                    node("Accumulator", "streams::accumulate", NativeHost, 1),
                ],
                edges: vec![
                    edge("burst", "Burst", "Sample", 0, SerDes, (4, 1)),
                    edge("samples", "Sample", "Decimate", 0, HybridBond, (1, 4)),
                    edge("blocks", "Decimate", "Accumulator", 0, SyncWire, (1, 2)),
                ],
            },
        },
        DagCase {
            name: "multirate_expand_1to3",
            args: vec![0x7654_3210, 0],
            spec: DagPipelineSpec {
                nodes: vec![
                    node("Expand", "streams::expand", PisaT, 2),
                    node("Fast", "streams::advance", OpticalMzi, 6),
                    node("Slow", "streams::fold", NativeHost, 6),
                    node("Collect", "streams::collect", Adiabatic2Lal, 2),
                ],
                edges: vec![
                    edge("fast", "Expand", "Fast", 0, OpticalWdm, (3, 1)),
                    edge("slow", "Expand", "Slow", 0, SerDes, (3, 1)),
                    edge("advanced", "Fast", "Collect", 0, SyncWire, (1, 3)),
                    edge("folded", "Slow", "Collect", 3, HybridBond, (1, 3)),
                ],
            },
        },
        DagCase {
            name: "diamond_commit_horizon",
            spec: commit,
            args: seeds,
        },
    ]
}
