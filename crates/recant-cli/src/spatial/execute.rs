use super::args::{Action, Args, Direction};
use super::report;
use crate::{exit::Exit, stages::fail};
use recant_engine::spatial_bridge::execute_and_verify_mir_parity;
use recant_mir::spatial::{
    SchedulePolicy, SpatialState, exec_backward, exec_forward, verify_schedule_invariance,
};
use recant_mir::spatial_ast::LoweredSpatialProgram;
use std::fmt::Display;

const MAX_STORE_WORDS: usize = 16 * 1024 * 1024;

fn stop(e: impl Display) -> Exit {
    fail(Exit::Stop, e)
}

fn bad_store(e: impl Display) -> Exit {
    fail(Exit::Usage, format!("invalid --store: {e}"))
}

pub(super) fn evaluate(net: &LoweredSpatialProgram, args: &Args) -> Result<String, Exit> {
    let reverse = args.direction == Direction::Reverse;
    let committed = !net.commit_order.is_empty();
    if committed && args.direction != Direction::Forward {
        return Err(stop("cannot reverse across a commit horizon"));
    }
    if net.flat_words > MAX_STORE_WORDS {
        return Err(fail(Exit::Limit, "spatial store exceeds 16777216 words"));
    }
    let zeros;
    let input = match args.store.as_deref() {
        Some(words) if words.len() != net.flat_words => {
            return Err(bad_store(format!(
                "expected {} words, got {}",
                net.flat_words,
                words.len()
            )));
        }
        Some(words) => words,
        None => {
            zeros = vec![0; net.flat_words];
            &zeros
        }
    };
    let initial = if reverse {
        net.project(input)
    } else {
        net.initial_state(input)
    }
    .map_err(bad_store)?;
    let program = &net.program;
    if args.action == Action::Retime {
        return super::retime::render(program, &initial, args);
    }
    if args.action == Action::Mir {
        let forward = verify_schedule_invariance(program, &initial).map_err(stop)?;
        let end = net.final_store(input, &forward).map_err(stop)?;
        let backward = if committed {
            None
        } else {
            let back = exec_backward(program, &forward.state, SchedulePolicy::ClockDriven)
                .map_err(stop)?;
            if back.state != initial || previous_store(net, &end, &back.state) != input {
                return Err(fail(Exit::Internal, "spatial MIR roundtrip mismatch"));
            }
            Some(back)
        };
        return Ok(report::mir(
            net,
            &forward,
            backward.as_ref(),
            &end,
            args.json,
        ));
    }
    let inverse;
    let active = if reverse {
        inverse = program.invert().map_err(stop)?;
        &inverse
    } else {
        program
    };
    let run = exec_forward(active, &initial, SchedulePolicy::RoundRobin).map_err(stop)?;
    let end = if reverse {
        let start = previous_store(net, input, &run.state);
        let restored = net.initial_state(&start).map_err(bad_store)?;
        let replay = exec_forward(program, &restored, SchedulePolicy::ClockDriven).map_err(stop)?;
        if net.final_store(&start, &replay).map_err(stop)? != input {
            return Err(bad_store(
                "forward replay differs from the supplied end store",
            ));
        }
        start
    } else {
        net.final_store(input, &run).map_err(stop)?
    };
    let timed = execute_and_verify_mir_parity(active, &initial).map_err(stop)?;
    let output = net.output_words(&run).map_err(stop)?;
    let restored = if args.direction == Direction::Roundtrip {
        let start = previous_store(net, &end, &timed.restored);
        if start != input {
            return Err(fail(Exit::Internal, "spatial fabric roundtrip mismatch"));
        }
        Some(start)
    } else {
        None
    };
    Ok(report::run(
        net,
        args,
        &timed,
        &end,
        &output,
        restored.as_deref(),
    ))
}

fn previous_store(net: &LoweredSpatialProgram, end: &[u32], state: &SpatialState) -> Vec<u32> {
    let mut start = end.to_vec();
    for slot in net.state_layout.values() {
        start[slot.flat] = state.registers[&slot.region][slot.reg];
    }
    for (id, ring) in &net.channel_layout {
        let capacity = ring.buffer.len();
        for cursor in [ring.head, ring.tail] {
            let pos = end[cursor] as usize;
            start[cursor] = ((pos + capacity - ring.words % capacity) % capacity) as u32;
        }
        let head = start[ring.head] as usize;
        let buffer = &mut start[ring.buffer.clone()];
        buffer.fill(0);
        for (offset, &word) in state.channels[id].iter().enumerate() {
            buffer[(head + offset) % capacity] = word;
        }
    }
    start
}
