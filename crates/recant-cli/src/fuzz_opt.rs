use super::Args;
use super::drive::requires;
use super::engine::{Execution, Fault, Runner};
use super::report::Failure;
use recant_mir::interp::State;
use recant_mir::ir::Module;

pub(super) fn replay_command(a: &Args, input: Option<&[u32]>) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\"'\"'"));
    let leading_dash_file = !a.stdin && a.file.starts_with('-');
    let mut command = if a.stdin {
        match &a.stdin_filepath {
            Some(path) => format!("recant fuzz - --stdin-filepath {}", quote(path)),
            None => "recant fuzz -".into(),
        }
    } else if leading_dash_file {
        "recant fuzz".into()
    } else {
        format!("recant fuzz {}", quote(&a.file))
    };
    command += &format!(
        " --seed {} --iterations {} --engine {} --max-steps {}{}",
        a.seed,
        a.iterations,
        a.engine.name(),
        a.max_steps,
        if a.opt { " --opt" } else { "" }
    );
    if a.named {
        command += " --named";
    }
    if a.zero_burn {
        command += " --zero-burn";
    }
    let input = input.filter(|input| !input.is_empty());
    if input.is_none() {
        for (path, value) in &a.sets {
            command += &format!(" --set {}", quote(&format!("{path}={value}")));
        }
        if let Some(n) = a.max_attempts {
            command += &format!(" --max-attempts {n}");
        }
    }
    if let Some(input) = input {
        command += &format!(
            " --replay {}",
            input
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        );
    }
    if leading_dash_file {
        command += &format!(" -- {}", quote(&a.file));
    }
    command
}

pub(super) fn check(
    base: &Runner<'_, '_>,
    optimized: Option<&Runner<'_, '_>>,
    input: &[u32],
) -> Option<Fault> {
    let invalid = if !requires(base.sub, input) {
        Some(("requires", "replay input violates requires"))
    } else if base.sub.zero.iter().any(|&i| input[i] != 0) {
        Some(("entry_zero", "replay input has a nonzero scope slot"))
    } else {
        None
    };
    if let Some((property, detail)) = invalid {
        return Some(Fault {
            property,
            detail: detail.into(),
            result: String::new(),
            horizon: false,
            replay_only: true,
        });
    }
    let start = State::flat(base.sub.program.vars.len(), input).expect("validated store width");
    let forward = base.forward(&start);
    let backward = base.backwards(&forward);
    let original = base.check(input, &forward, &backward);
    let Some(opt) = optimized else {
        return original;
    };
    let optimized = opt.forward(&start);
    let reversed = opt.backwards(&optimized);
    let parity = compare(base, &forward, &optimized, "forward", true).or_else(|| {
        (forward.iter().chain(&optimized).all(|r| r.outcome.is_ok()))
            .then(|| compare(base, &backward, &reversed, "backward", false))
            .flatten()
    });
    let optimized = opt.check(input, &optimized, &reversed);
    parity.or(original).or(optimized)
}

fn compare(
    base: &Runner<'_, '_>,
    original: &[Execution],
    optimized: &[Execution],
    direction: &str,
    outputs: bool,
) -> Option<Fault> {
    let n = base.sub.program.vars.len();
    for (a, b) in original.iter().zip(optimized) {
        if a.outcome != b.outcome || (outputs && (a.output != b.output || a.horizon != b.horizon)) {
            return Some(Fault {
                property: "opt_parity",
                detail: format!(
                    "{direction}: unoptimized {} out {:?}; optimized {} out {:?}",
                    a.detail(n),
                    a.output,
                    b.detail(n),
                    b.output
                ),
                result: a.result(n, base.uses_memory),
                horizon: a.horizon,
                replay_only: true,
            });
        }
    }
    None
}

pub(super) fn zero_burn(a: &Args, m: &Module) -> Option<Failure> {
    let burns = crate::zero_burn_gate::module_burns(m);
    let replay_command = replay_command(a, a.replay.as_deref());
    (a.zero_burn && burns > 0).then(|| Failure {
        fault: Fault {
            property: "zero_burn",
            detail: crate::zero_burn_gate::detail(a.path(), burns),
            result: String::new(),
            horizon: false,
            replay_only: true,
        },
        input: Vec::new(),
        run_line: replay_command.clone(),
        replay_command,
        named: None,
        kind: "shrunk",
        shrunk: false,
        corpus_file: None,
    })
}
