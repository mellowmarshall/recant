use super::{fixtures::*, native::Native};
use recant_mir::spatial::{ChannelOp::*, SchedulePolicy::*, *};
use std::fmt::Write;

pub const REPEAT: u32 = 20;

pub fn feedback() -> SpatialProgram {
    let mut p = linear(1, 1);
    let ba = ChannelId(4);
    p.topology
        .channels
        .push(channel(ba, B, A, LinkKind::SerDes));
    p.regions[0].ops.push(recv(ba, 0));
    p.regions[1].ops.insert(0, send(ba, 0));
    let mut idle = p.topology.regions[0].clone();
    idle.id = RegionId(3);
    idle.name = "idle".into();
    idle.local_words = 0;
    p.regions.push(RegionProgram {
        region: idle.id,
        ops: vec![],
        allows_horizon: false,
    });
    p.topology.regions.push(idle);
    p
}

fn parallel_commits() -> SpatialProgram {
    let mut p = diamond();
    for trace in &mut p.regions[1..3] {
        trace.allows_horizon = true;
        let Recv { channel, .. } = trace.ops[0] else {
            unreachable!()
        };
        trace.ops[0] = Commit { channel };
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
    p
}

pub fn cases() -> Vec<(&'static str, SpatialProgram)> {
    let mut programs = suite().to_vec();
    for (i, name) in ["wrap1", "wrap2", "wrap3", "wrap4"].into_iter().enumerate() {
        programs.push((name, linear(i + 1, 61)));
    }
    let mut narrow = linear(3, 5);
    narrow.topology.channels[0].word_bits = 8;
    programs.extend([
        ("narrow", narrow),
        ("feedback", feedback()),
        ("parallel commits", parallel_commits()),
    ]);
    programs
}

fn words(data: impl IntoIterator<Item = u32>) -> String {
    data.into_iter()
        .map(|word| word.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

pub fn input(state: &SpatialState) -> String {
    state
        .registers
        .iter()
        .filter(|(_, regs)| !regs.is_empty())
        .map(|(id, regs)| format!("r{}:{}", id.0, words(regs.iter().copied())))
        .collect::<Vec<_>>()
        .join(";")
}

/// Compute the entire report in declared trace and stable channel order.
/// The spin count is the only field that depends on the native interleaving.
pub fn expected(p: &SpatialProgram, run: &Execution, repeat: u32) -> String {
    let mut out = String::from(r#"{"regions":["#);
    for (i, body) in p.regions.iter().enumerate() {
        let r = p
            .topology
            .regions
            .iter()
            .find(|r| r.id == body.region)
            .unwrap();
        if i != 0 {
            out.push(',');
        }
        write!(out,
            r#"{{"id":{},"name":{:?},"arch":"{}","clock_period_ps":{},"threads":{repeat},"registers":[{}]}}"#,
            r.id.0, r.name, r.arch.name(), r.clock_period_ps, words(run.state.registers[&r.id].iter().copied())).unwrap();
    }
    out.push_str(r#"],"channels":["#);
    for (i, (id, queue)) in run.state.channels.iter().enumerate() {
        let ch = p.topology.channels.iter().find(|ch| ch.id == *id).unwrap();
        if i != 0 {
            out.push(',');
        }
        write!(out,
            r#"{{"id":{},"name":{:?},"src":{},"dst":{},"capacity":{},"queue":[{}],"transfers":[{}]}}"#,
            id.0, ch.name, ch.src.0, ch.dst.0, ch.capacity, words(queue.iter().copied()),
            words(run.transfers.get(id).into_iter().flatten().copied())).unwrap();
    }
    let mut receipts = Vec::new();
    for (id, log) in &run.committed {
        for word in log {
            receipts.push(format!(r#"{{"channel_id":{},"word":{word}}}"#, id.0));
        }
    }
    let count = run.transfers.values().map(Vec::len).sum::<usize>();
    write!(out, r#"],"commits":[{}],"steps":{},"transfers":{count},"repeat":{repeat},"total_transfers":{},"backpressure_spins":0,"cost":{}}}"#,
        receipts.join(","), run.schedule.len(), count as u64 * u64::from(repeat), cost::report(p).unwrap().to_json()).unwrap();
    out
}

pub fn normalize(report: &str) -> String {
    let key = r#","backpressure_spins":"#;
    let mut parts = report.split(key);
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        let (n, tail) = part.split_once(',').unwrap();
        assert_eq!(n.parse::<u64>().unwrap().to_string(), n);
        write!(out, "{key}0,{tail}").unwrap();
    }
    out
}

pub fn verify(bin: &Native, p: &SpatialProgram, start: &SpatialState) -> String {
    let execute = |state: &SpatialState, options: &[&str]| {
        let seed = input(state);
        let mut args = vec!["--json"];
        if !seed.is_empty() {
            args.extend(["--input", &seed]);
        }
        args.extend_from_slice(options);
        bin.success(&args)
    };
    let n = REPEAT.to_string();
    let run = exec_forward(p, start, RoundRobin).unwrap();
    let forward = expected(p, &run, REPEAT);
    let witness = execute(start, &["--repeat", &n]);
    assert_eq!(normalize(&witness), forward);
    let undo = exec_backward(p, &run.state, ClockDriven);
    if !run.committed.is_empty() {
        assert!(matches!(undo, Err(SpatialError::IrreversibleCommit(_))));
        for mode in ["--backward", "--roundtrip"] {
            bin.rejects(&[mode], "cannot invert a Commit horizon");
        }
        return witness;
    }
    let undo = undo.unwrap();
    assert_eq!(&undo.state, start);
    let backward = expected(p, &undo, 1);
    assert_eq!(normalize(&execute(&run.state, &["--backward"])), backward);
    let both = execute(start, &["--roundtrip", "--repeat", &n]);
    let backward = expected(p, &undo, REPEAT);
    assert_eq!(
        normalize(&both),
        format!(r#"{{"forward":{forward},"backward":{backward},"restored":true}}"#)
    );
    both
}

pub fn check_case(bin: &Native, name: &str, p: &SpatialProgram) -> String {
    let mut start = initial(p);
    if name == "narrow" {
        start.registers.insert(A, vec![0, 1, 127, 128, 255]);
        check_guards(bin, p);
    }
    if name == "feedback" {
        let mut full = start.clone();
        for q in full.channels.values_mut() {
            q.push_back(1);
        }
        assert_eq!(
            exec_forward(p, &full, RoundRobin),
            Err(SpatialError::Deadlock)
        );
        assert_eq!(
            exec_backward(p, &full, RoundRobin),
            Err(SpatialError::Deadlock)
        );
        bin.rejects(&["--queue", "c70:1;c4:1", "--json"], "DEADLOCK");
        bin.rejects(&["--queue", "c70:1;c4:1", "--backward"], "DEADLOCK");
    }
    if name == "wrap3" {
        check_resident(bin, p);
    }
    verify(bin, p, &start)
}

pub fn check_guards(bin: &Native, p: &SpatialProgram) {
    let overflow = 1u32 << p.topology.channels[0].word_bits;
    for (back, from, to) in [(false, A, B), (true, B, A)] {
        let mut state = SpatialState::zeroed(&p.topology).unwrap();
        let execute = if back { exec_backward } else { exec_forward };
        let mode = if back { "--backward" } else { "--json" };
        state.registers.get_mut(&from).unwrap()[0] = overflow;
        assert_eq!(
            execute(p, &state, RoundRobin),
            Err(SpatialError::WordTooWide(AB, overflow))
        );
        bin.rejects(&[mode, "--input", &input(&state)], "word_bits overflow");
        state.registers.get_mut(&from).unwrap()[0] = 0;
        state.registers.get_mut(&to).unwrap()[0] = 1;
        assert_eq!(
            execute(p, &state, RoundRobin),
            Err(SpatialError::NonZeroTarget(to, 0))
        );
        bin.rejects(&[mode, "--input", &input(&state)], "non-zero destination");
    }
}

pub fn check_resident(bin: &Native, p: &SpatialProgram) {
    for q in [vec![1], vec![0, 2], vec![7, 0, 9]] {
        let mut start = initial(p);
        start.channels.insert(AB, q.into());
        let run = exec_forward(p, &start, ProducerFirst).unwrap();
        let undo = exec_backward(p, &run.state, ConsumerFirst).unwrap();
        assert_eq!(undo.state, start);
        for (backward, state, result) in [(false, &start, &run), (true, &run.state, &undo)] {
            let fifo = state.channels[&AB]
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let seed = input(state);
            let queue = format!("c70:{fifo}");
            let mut args = vec![
                "--json", "--queue", &queue, "--input", &seed, "--repeat", "3",
            ];
            if backward {
                args.push("--backward");
            }
            let report = bin.success(&args);
            assert_eq!(normalize(&report), expected(p, result, 3));
        }
    }
}
