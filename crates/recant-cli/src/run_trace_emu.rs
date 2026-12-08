use crate::{args::RunOpts, exit::Exit, run_trace_json, stages};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir;
use recant_mir::{interp::State, wf::Checked};
use recant_syntax::render::string;

pub(crate) fn run(
    c: &Checked,
    opts: &RunOpts,
    input: &[u32],
    start: State,
) -> Result<crate::stages::Finished, Exit> {
    let b = stages::build_mem(c, start.mem.len() as u32)?;
    let dir = if opts.backward {
        Dir::Backward
    } else {
        Dir::Forward
    };
    let mut machine = b.load(&start.words(), dir);
    machine.input.extend(input);
    let mut state = start;
    let mut outputs = Vec::new();
    let mut steps = 0u64;
    let result = b.run_observed(
        machine,
        opts.steps,
        |_| steps += 1,
        |m| {
            state = State::flat(c.module().vars.len(), &b.store(m)).expect("compiled store width");
            for (cell, park) in state.vars.iter_mut().zip(b.parks(m)) {
                cell.park = park;
            }
            outputs.clone_from(&m.output);
        },
    );
    let (exit, failure) = match result {
        Outcome::Done(_) => (Exit::Ok, None),
        Outcome::Assert(_) => (Exit::Stop, Some("SAssert".into())),
        Outcome::Trap(trap, at) => match b.core_stop(trap, &at) {
            Some(stop) => (Exit::Stop, Some(stop.name().into())),
            None => (Exit::Trap, Some(trap.to_string())),
        },
        Outcome::Limit => (Exit::Limit, Some("limit".into())),
        Outcome::Contract(_) => (Exit::Trap, Some("contract".into())),
        Outcome::Unclean(_) => (Exit::Internal, Some("unclean".into())),
    };
    let fields = run_trace_json::store(&c.module().vars, &state);
    let dir = if opts.backward { "backward" } else { "forward" };
    let mut text = format!(
        "{{\"ok\":{},\"direction\":{},\"engine\":\"emu\",\"steps\":{steps},{fields}",
        exit == Exit::Ok,
        string(dir)
    );
    match failure {
        None => text += &format!(",\"final_store\":{{{fields}}}"),
        Some(why) => {
            text += &format!(
                ",\"stop\":{},\"stop_location\":null,\"backtrace\":[],\"store_at_stop\":{{{fields}}}",
                string(&why)
            )
        }
    }
    let last = (exit == Exit::Ok).then(|| state.words());
    Ok((
        text + &run_trace_json::outputs(&outputs) + "}\n",
        exit,
        last,
    ))
}
