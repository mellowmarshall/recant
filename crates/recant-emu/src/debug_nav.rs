use crate::debug::{RunReport, Session, Stop};
use crate::machine::{Dir, Trap};

impl Session {
    #[doc = "Travel to the step position `target` counted from the initial state, ignoring breakpoints and watchpoints. Step backward when the target is earlier; if a horizon such as `BURN` blocks that, replay forward from the initial state. The whole command shares one step limit, and a trap or the limit stops it where it is."]
    pub fn goto(&mut self, target: u64) -> RunReport {
        let target = i128::from(target);
        let distance = |from: i128, to: i128| u64::try_from(to - from).unwrap_or(u64::MAX);
        let mut budget = self.max_steps;
        if target >= self.position {
            let count = distance(self.position, target);
            return self.travel(Dir::Forward, count, &mut budget);
        }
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
        self.machine.clone_from(&self.initial);
        self.position = 0;
        let replay = self.travel(Dir::Forward, distance(0, target), &mut budget);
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
