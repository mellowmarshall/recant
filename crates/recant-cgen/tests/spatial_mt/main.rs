#![doc = "Differential tests for the C11 spatial actor backend."]

#[path = "../../examples/spatial/fixtures.rs"]
mod fixtures;
#[path = "../../examples/spatial_mt/native.rs"]
mod native;
#[path = "../../examples/spatial_mt/verify.rs"]
mod verify;

use fixtures::*;
use native::Native;
use recant_cgen::spatial_mt::{SpatialCgenError, emit_spatial_mt};
use recant_mir::spatial::{ChannelOp::*, SchedulePolicy::*, *};
use verify::*;

fn build(p: &SpatialProgram) -> Native {
    Native::compile(&emit_spatial_mt(p).unwrap(), "cc", &["-O2"]).unwrap()
}

#[test]
fn canonical_networks() {
    for (name, p) in cases() {
        check_case(&build(&p), name, &p);
    }
}

#[test]
fn reject_before_emission() {
    let mut p = feedback();
    for trace in &mut p.regions {
        trace.ops.reverse();
    }
    assert_eq!(
        emit_spatial_mt(&p),
        Err(SpatialCgenError::Invalid(SpatialError::Deadlock))
    );
    let mut p = linear(1, 1);
    p.regions[1].ops[0] = Commit { channel: AB };
    assert_eq!(
        emit_spatial_mt(&p),
        Err(SpatialCgenError::Invalid(SpatialError::HorizonRequired(
            B, AB
        )))
    );
    p.regions[1].ops[0] = recv(AB, 0);
    p.regions[0].ops.push(SwapReg { a: 0, b: 0 });
    assert_eq!(
        emit_spatial_mt(&p),
        Err(SpatialCgenError::AliasedSwap(A, 0))
    );
    p.topology.channels[0].capacity = 0;
    assert_eq!(
        emit_spatial_mt(&p),
        Err(SpatialCgenError::Invalid(SpatialError::ZeroCapacity(AB)))
    );
}

#[test]
fn widths_and_destination_guards() {
    for bits in [1, 8, 16, 31] {
        let mut p = linear(1, 1);
        p.topology.channels[0].word_bits = bits;
        let bin = build(&p);
        let mut start = initial(&p);
        start.registers.insert(A, vec![(1 << bits) - 1]);
        verify(&bin, &p, &start);
        check_guards(&bin, &p);
    }
}

#[test]
fn rings_with_resident_words_and_reverse_first() {
    let p = linear(3, 7);
    let bin = build(&p);
    check_resident(&bin, &p);
    let inverse = p.invert().unwrap();
    let end = exec_forward(&p, &initial(&p), RoundRobin).unwrap().state;
    verify(&build(&inverse), &inverse, &end);
}

#[test]
fn empty_shapes_and_local_arithmetic() {
    let unused = linear(2, 0);
    let mut local = unused.clone();
    local.topology.channels.clear();
    local.topology.regions[1].local_words = 1;
    local.regions[0].ops = vec![
        AddImm {
            reg: 0,
            imm: u32::MAX,
        },
        RotlImm { reg: 0, bits: 0 },
        RotlImm { reg: 0, bits: 32 },
        RotlImm {
            reg: 0,
            bits: u32::MAX,
        },
    ];
    for p in [SpatialProgram::default(), unused, local] {
        let mut state = SpatialState::zeroed(&p.topology).unwrap();
        if let Some(word) = state.registers.get_mut(&A).and_then(|v| v.first_mut()) {
            *word = 4;
        }
        let src = emit_spatial_mt(&p).unwrap();
        let bin = Native::compile(
            &src,
            "cc",
            &[
                "-O2",
                "-fsanitize=undefined",
                "-fno-sanitize-recover=undefined",
            ],
        )
        .unwrap();
        assert!(bin.success(&["--roundtrip"]).contains("restored"));
        verify(&bin, &p, &state);
    }
}

#[test]
fn escaped_names_and_analytical_cost() {
    let mut p = diamond();
    p.topology.channels[0].name = "??/\"%n\\λ".repeat(1100);
    p.topology.regions[0].name = "a\0b\n\t\u{1f}??/\"\\λ".into();
    let bin = build(&p);
    let json = bin.success(&["--json"]);
    assert!(json.contains(r#""name":"a\u0000b\u000a\u0009\u001f??/\"\\λ""#));
    let costs = cost::report(&p).unwrap();
    assert!(json.contains(&costs.to_json()));
    assert!(bin.success(&[]).contains(costs.to_markdown().trim_end()));
}

#[test]
fn cli_rejects_invalid_inputs() {
    let bin = build(&linear(1, 1));
    for (args, reason) in [
        (&["--repeat", "0"][..], "invalid repeat count"),
        (&["--repeat", "3x"], "invalid repeat count"),
        (&["--repeat", "-1"], "expected an unsigned decimal word"),
        (&["--repeat", "4294967296"], "decimal word overflow"),
        (&["--repeat"], "unknown option or missing value"),
        (
            &["--repeat", "1", "--repeat", "1"],
            "unknown or repeated option",
        ),
        (&["--input", "r17:1;r17:2"], "unknown or repeated region"),
        (&["--input", "r17:1,2"], "too many registers"),
        (&["--queue", "c70:1,2"], "full channel"),
        (&["--queue", "c70:1;c70:2"], "unknown or repeated channel"),
        (
            &["--roundtrip", "--queue", "c70:0"],
            "roundtrip needs forward mode and empty queues",
        ),
        (
            &["--backward", "--roundtrip"],
            "roundtrip needs forward mode and empty queues",
        ),
    ] {
        bin.rejects(args, reason);
    }
}

#[test]
fn slot_and_restoration_faults_are_detected() {
    let src = emit_spatial_mt(&linear(1, 1)).unwrap();
    for (at, fault, reason) in [
        (
            "run(backward);",
            "channels[0].buf[0] = 1; run(backward);",
            "non-zero FIFO slot",
        ),
        (
            "run(1);",
            "run(1); regions[0].regs[0] ^= 1;",
            "roundtrip register mismatch",
        ),
        (
            "check_channels();",
            "channels[0].buf[0] = 1; check_channels();",
            "non-zero empty FIFO slot",
        ),
    ] {
        let changed = src.replacen(at, fault, 1);
        assert_ne!(changed, src);
        let bin = Native::compile(&changed, "cc", &["-O2"]).unwrap();
        bin.rejects(&["--roundtrip", "--repeat", "2"], reason);
    }
}

#[test]
fn sanitized_wraparound() {
    if native::available("cc", native::TSAN) {
        let p = linear(3, 127);
        let bin = Native::compile(&emit_spatial_mt(&p).unwrap(), "cc", native::TSAN).unwrap();
        verify(&bin, &p, &initial(&p));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn stdout_flush_failure_is_reported() {
    let src = emit_spatial_mt(&SpatialProgram::default()).unwrap();
    let src = src.replace(
        "    allocate();",
        "    if (!freopen(\"/dev/full\", \"w\", stdout)) return 2;\n    allocate();",
    );
    let (status, _, err) = Native::compile(&src, "cc", &["-O2"])
        .unwrap()
        .run(&["--json"]);
    assert_eq!(status.code(), Some(1));
    assert!(err.is_empty());
}
