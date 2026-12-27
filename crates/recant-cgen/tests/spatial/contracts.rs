use super::*;
use recant_cgen::spatial::{SpatialCgenError, emit_spatial};
use recant_mir::spatial::{LinkKind::*, SpatialError::*};

#[test]
fn static_failures_are_typed() {
    let invalid = |p: &SpatialProgram, why: SpatialError| {
        assert_eq!(wf::check(p), Err(why.clone()));
        assert_eq!(emit_spatial(p), Err(SpatialCgenError::Invalid(why)));
    };
    let mut p = linear(1, 1);
    for width in [0, 65] {
        p.topology.channels[0].word_bits = width;
        invalid(&p, InvalidWidth(AB, width));
    }
    p.topology.channels[0].word_bits = 1;
    p.topology.channels[0].capacity = 0;
    invalid(&p, ZeroCapacity(AB));
    p.topology.channels[0].capacity = 1;
    p.topology.channels[0].src = B;
    invalid(&p, SelfLoop(AB));
    p.topology.channels[0].src = RegionId(11);
    invalid(&p, UnknownRegion(RegionId(11)));
    p.topology.channels[0].src = A;
    p.regions[0].ops[0] = send(ChannelId(1), 0);
    invalid(&p, UnknownChannel(ChannelId(1)));
    p.regions[0].ops[0] = send(AB, 1);
    invalid(&p, RegisterOutOfBounds(A, 1));
    p.regions[0].ops[0] = recv(AB, 0);
    invalid(&p, WrongConsumer(A, AB));
    p.regions[0].ops.clear();
    invalid(&p, TokenImbalance(AB, 0, 1));
    p.regions[0].ops = vec![XorReg { dst: 0, src: 0 }, send(AB, 0)];
    invalid(&p, AliasedXor(A, 0));
    p.regions[0].ops[0] = SwapReg { a: 0, b: 0 };
    assert_eq!(emit_spatial(&p), Err(SpatialCgenError::AliasedSwap(A, 0)));
    p.regions[0].ops.remove(0);
    p.regions[1].ops[0] = Commit { channel: AB };
    invalid(&p, HorizonRequired(B, AB));
    p.regions[1].ops[0] = Unrecv {
        channel: AB,
        reg: 0,
    };
    invalid(&p, MixedDirection(AB));
}

#[test]
fn feedback_deadlock_in_validation_and_native_execution() {
    let mut p = linear(1, 1);
    let ba = ChannelId(4);
    p.topology.channels.push(channel(ba, B, A, SerDes));
    p.regions[0].ops.push(recv(ba, 0));
    p.regions[1].ops.insert(0, send(ba, 0));
    let mut state = initial(&p);
    for q in state.channels.values_mut() {
        q.push_back(1);
    }
    assert_eq!(exec_forward(&p, &state, RoundRobin), Err(Deadlock));
    each_build(&p, |bin| {
        verify(bin, &p, &initial(&p));
        bin.rejects(&["--queue", "c70:1;c4:1", "--json"], "deadlock");
    });
    for body in &mut p.regions {
        body.ops.reverse();
    }
    assert_eq!(emit_spatial(&p), Err(SpatialCgenError::Invalid(Deadlock)));
}

#[test]
fn narrow_widths_and_nonzero_destinations_in_both_directions() {
    for bits in [1, 8, 16, 31] {
        let mut p = linear(1, 1);
        p.topology.channels[0].word_bits = bits;
        let mut start = initial(&p);
        let overflow = 1u32 << bits;
        start.registers.get_mut(&A).unwrap()[0] = overflow - 1;
        let mut bad = start.clone();
        bad.registers.get_mut(&A).unwrap()[0] = overflow;
        assert_eq!(
            exec_forward(&p, &bad, RoundRobin),
            Err(WordTooWide(AB, overflow))
        );
        let mut occupied = start.clone();
        occupied.registers.get_mut(&B).unwrap()[0] = 1;
        assert_eq!(
            exec_forward(&p, &occupied, RoundRobin),
            Err(NonZeroTarget(B, 0))
        );
        assert_eq!(
            exec_backward(&p, &occupied, RoundRobin),
            Err(NonZeroTarget(A, 0))
        );
        each_build(&p, |bin| {
            verify(bin, &p, &start);
            bin.rejects(&["--input", &format!("r17:{overflow}")], "word_bits");
            bin.rejects(
                &["--backward", "--input", &format!("r2:{overflow}")],
                "word_bits",
            );
            bin.rejects(&["--input", "r17:0;r2:1"], "non-zero destination");
            bin.rejects(
                &["--input", "r17:1;r2:0", "--backward"],
                "non-zero destination",
            );
        });
    }
}

#[test]
fn malformed_arguments_are_rejected() {
    let bin = Native::compile(&linear(1, 1), "cc", &["-O2"]);
    for args in [
        &["--policy", "unknown"][..],
        &["--input"],
        &["--queue", "c70:1,2"],
        &["--input", "r17:0;r17:4"],
        &["--input", "r17:1,2"],
        &["--input", "r17:-1"],
        &["--input", "r17:4294967296"],
        &["--input", "r17:1;"],
        &["--input", "r55:1"],
        &["--roundtrip", "--backward"],
    ] {
        bin.rejects(args, "spatial:");
    }
}

#[test]
fn commitments_on_independent_links_in_issue_order() {
    let mut p = diamond();
    for body in &mut p.regions[1..3] {
        let Recv { channel, .. } = body.ops[0] else {
            unreachable!()
        };
        body.allows_horizon = true;
        body.ops[0] = Commit { channel };
    }
    let sink = &mut p.regions[3];
    sink.allows_horizon = true;
    sink.ops.pop();
    for op in &mut sink.ops {
        let Recv { channel, .. } = *op else {
            unreachable!()
        };
        *op = Commit { channel };
    }
    p.topology
        .regions
        .iter_mut()
        .find(|r| r.id == sink.region)
        .unwrap()
        .local_words = 0;
    let bin = Native::compile(&p, "cc", &["-O2"]);
    assert_eq!(verify(&bin, &p, &initial(&p)), 0);
}
