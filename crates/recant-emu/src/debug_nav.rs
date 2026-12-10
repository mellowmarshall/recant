use crate::debug::{RunReport, Session, Stop};
use crate::machine::{Dir, Trap};

impl Session {
    #[doc = "Travel to the step position `target` counted from the initial state, ignoring breakpoints and watchpoints. Step backward when the target is earlier; if a horizon such as `BURN` blocks that, replay forward from the initial state. The whole command shares one step limit, and a trap or the limit stops it where it is, except that a replay the remaining limit cannot finish is refused before it starts: the session keeps its machine, position and totals and reports `Limit` after 0 steps."]
    pub fn goto(&mut self, target: u64) -> RunReport {
        self.goto_position(i128::from(target))
    }

    #[doc = "Travel like `goto` to a signed step position. A position below 0 is reachable only by backward steps, so a horizon on the way to it stops the command there."]
    pub fn goto_position(&mut self, target: i128) -> RunReport {
        let distance = |from: i128, to: i128| u64::try_from(to - from).unwrap_or(u64::MAX);
        let mut budget = self.max_steps;
        if target >= self.position {
            let count = distance(self.position, target);
            return self.travel(Dir::Forward, count, &mut budget);
        }
        let saved = (self.machine.clone(), self.position, self.totals.clone());
        let back = self.travel(Dir::Backward, distance(target, self.position), &mut budget);
        if !matches!(
            back.stop,
            Stop::Trap {
                trap: Trap::THorizon,
                ..
            }
        ) {
            return back;
        }
        if target < 0 {
            return back;
        }
        let replay_steps = distance(0, target);
        if replay_steps > budget {
            (self.machine, self.position, self.totals) = saved;
            return RunReport {
                steps: 0,
                stop: Stop::Limit,
            };
        }
        self.machine.clone_from(&self.initial);
        self.position = 0;
        let replay = self.travel(Dir::Forward, replay_steps, &mut budget);
        RunReport {
            steps: back.steps + replay.steps,
            stop: replay.stop,
        }
    }

    fn travel(&mut self, direction: Dir, count: u64, budget: &mut u64) -> RunReport {
        for steps in 0..count {
            if *budget == 0 {
                return RunReport {
                    steps,
                    stop: Stop::Limit,
                };
            }
            *budget -= 1;
            let (pc, instr) = self.fetch(direction);
            if let Some(trap) = self.exec(direction, instr) {
                return RunReport {
                    steps,
                    stop: Stop::Trap { pc, trap },
                };
            }
        }
        RunReport {
            steps: count,
            stop: Stop::Completed,
        }
    }
}
