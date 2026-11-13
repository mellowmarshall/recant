//! A call in the R-MIR encoding (`crate::rmir`): the callee inlined (an
//! `uncall` the callee's inverse, as the interpreter runs it) from its
//! arguments' words and flags, its stops the caller's under the call's
//! guard, its sites the caller's with that guard, and its results' words
//! and flags, and its memory, the caller's after the call.

use crate::rmir::{Arrival, Body, Enc, EncodeError};
use crate::rmir_block::Site;
use crate::rmir_state::Side;
use crate::smtlib::{and, not};
use recant_mir::ir::{Dir, Value};
use std::collections::HashMap;

impl Body<'_> {
    /// The call of procedure `proc` in direction `dir` with `args`, giving
    /// `results`, under `guard`, from the words `env` and state `side`.
    pub(crate) fn call(
        &mut self,
        e: &mut Enc,
        guard: &str,
        (env, side): (&mut HashMap<Value, String>, &mut Side),
        (dir, proc): (Dir, usize),
        (args, results): (&[Value], &[Value]),
    ) -> Result<(), EncodeError> {
        let callee =
            e.m.procs
                .get(proc)
                .ok_or_else(|| self.malformed(format!("no procedure {proc}")))?;
        if e.stack.contains(&proc) {
            return Err(EncodeError::Recursion {
                proc: callee.name.clone(),
            });
        }
        let words = args
            .iter()
            .map(|v| self.read(env, *v))
            .collect::<Result<Vec<_>, _>>()?;
        args.iter().for_each(|v| drop(env.remove(v)));
        let at = Arrival {
            guard: "true".to_string(),
            words,
            parks: side.take(args),
            side: Side {
                parks: HashMap::new(),
                ..side.clone()
            },
        };
        e.stack.push(proc);
        let run = e.proc((callee, Some(proc)), dir, at);
        e.stack.pop();
        let run = run?;
        self.callee_fuel = self.callee_fuel.max(run.fuel);
        self.stop(e, guard, (not(&run.ok), run.stop), (None, None));
        self.sites.extend(run.sites.into_iter().map(|s| Site {
            when: and(&[guard.to_string(), s.when]),
            ..s
        }));
        env.extend(results.iter().copied().zip(run.store));
        side.put(results, &run.parks);
        if let (Some(m), Some(a)) = (&mut side.mem, run.mem) {
            m.array = a;
        }
        Ok(())
    }
}
