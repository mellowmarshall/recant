use std::error::Error;
use std::io::Write;

use crate::debug::{Session, Watch};
use crate::debug_cond::Cond;
use crate::debug_display;

impl Session {
    #[doc = "Set an unconditional breakpoint at a program word, clearing any condition. Return whether it was newly inserted."]
    pub fn add_break(&mut self, pc: u32) -> Result<bool, String> {
        self.add_break_if(pc, None)
    }

    #[doc = "Set an enabled breakpoint at a program word that stops only when `cond` holds, or always when `cond` is `None`. Return whether it was newly inserted."]
    pub fn add_break_if(&mut self, pc: u32, cond: Option<Cond>) -> Result<bool, String> {
        if self.machine.prog.get(pc as usize).is_none() {
            return Err(format!("PC {pc} is outside program memory"));
        }
        match cond {
            Some(cond) => self.break_conds.insert(pc, cond),
            None => self.break_conds.remove(&pc),
        };
        self.breaks_off.remove(&pc);
        Ok(self.breaks.insert(pc))
    }

    #[doc = "The condition of the breakpoint at `pc`, if it has one."]
    pub fn break_cond(&self, pc: u32) -> Option<&Cond> {
        self.break_conds.get(&pc)
    }

    #[doc = "Remove a breakpoint and its condition. Return whether it existed."]
    pub fn delete_break(&mut self, pc: u32) -> bool {
        self.break_conds.remove(&pc);
        self.breaks_off.remove(&pc);
        self.breaks.remove(&pc)
    }

    #[doc = "Add an unconditional watchpoint and return its zero-based index. Reuse the index of an existing watch and clear its condition."]
    pub fn add_watch(&mut self, watch: Watch) -> Result<usize, String> {
        self.add_watch_if(watch, None)
    }

    #[doc = "Add an enabled watchpoint that stops only when its value changes and `cond` holds after the step. Reuse the index of an existing watch and replace its condition."]
    pub fn add_watch_if(&mut self, watch: Watch, cond: Option<Cond>) -> Result<usize, String> {
        if watch.read(&self.machine).is_none() {
            return Err(format!("{watch} is outside the machine's state"));
        }
        if let Some(index) = self.watches.iter().position(|&w| w == watch) {
            self.watch_conds[index] = cond;
            self.watches_on[index] = true;
            return Ok(index);
        }
        self.watches.push(watch);
        self.watch_conds.push(cond);
        self.watches_on.push(true);
        Ok(self.watches.len() - 1)
    }

    #[doc = "The condition of the watchpoint at `index`, if it has one."]
    pub fn watch_cond(&self, index: usize) -> Option<&Cond> {
        self.watch_conds.get(index)?.as_ref()
    }

    #[doc = "Remove a watchpoint, its condition and its enabled state by zero-based index. Later indices shift down by one."]
    pub fn unwatch(&mut self, index: usize) -> Option<Watch> {
        (index < self.watches.len()).then(|| {
            self.watch_conds.remove(index);
            self.watches_on.remove(index);
            self.watches.remove(index)
        })
    }

    #[doc = "Enable or disable the breakpoint at `pc`. A disabled breakpoint keeps its condition but never stops execution. Return whether a breakpoint exists at `pc`."]
    pub fn set_break_enabled(&mut self, pc: u32, enabled: bool) -> bool {
        if !self.breaks.contains(&pc) {
            return false;
        }
        if enabled {
            self.breaks_off.remove(&pc);
        } else {
            self.breaks_off.insert(pc);
        }
        true
    }

    #[doc = "Whether a breakpoint exists at `pc` and is enabled."]
    pub fn break_enabled(&self, pc: u32) -> bool {
        self.breaks.contains(&pc) && !self.breaks_off.contains(&pc)
    }

    #[doc = "Enable or disable the watchpoint at `index`. A disabled watchpoint keeps its index and condition but never stops execution. Return whether the index exists."]
    pub fn set_watch_enabled(&mut self, index: usize, enabled: bool) -> bool {
        self.watches_on
            .get_mut(index)
            .map(|on| *on = enabled)
            .is_some()
    }

    #[doc = "Whether a watchpoint exists at `index` and is enabled."]
    pub fn watch_enabled(&self, index: usize) -> bool {
        self.watches_on.get(index).copied().unwrap_or(false)
    }

    #[doc = "Enable or disable every breakpoint. Every breakpoint and its condition stay. Return how many breakpoints exist."]
    pub fn set_all_breaks_enabled(&mut self, enabled: bool) -> usize {
        if enabled {
            self.breaks_off.clear();
        } else {
            self.breaks_off.clone_from(&self.breaks);
        }
        self.breaks.len()
    }

    #[doc = "Enable or disable every watchpoint. Every watch index and condition stay. Return how many watchpoints exist."]
    pub fn set_all_watches_enabled(&mut self, enabled: bool) -> usize {
        self.watches_on.fill(enabled);
        self.watches.len()
    }

    #[doc = "Enable or disable every display. Every display ID stays. Return how many displays exist."]
    pub fn set_all_displays_enabled(&mut self, enabled: bool) -> usize {
        let command = if enabled { "enable" } else { "disable" };
        let ids: Vec<u64> = self.displays.keys().copied().collect();
        for id in &ids {
            let _ = debug_display::toggle(self, &mut std::io::sink(), command, &id.to_string());
        }
        ids.len()
    }

    #[doc = "Remove every breakpoint with its condition and enabled state. Return how many breakpoints were removed."]
    pub fn clear_breaks(&mut self) -> usize {
        let removed = self.breaks.len();
        self.breaks.clear();
        self.break_conds.clear();
        self.breaks_off.clear();
        removed
    }

    #[doc = "Remove every watchpoint with its condition and enabled state. Return how many watchpoints were removed."]
    pub fn clear_watches(&mut self) -> usize {
        let removed = self.watches.len();
        self.watches.clear();
        self.watch_conds.clear();
        self.watches_on.clear();
        removed
    }

    #[doc = "Remove every display. Return how many displays were removed. Later displays get new IDs: a removed ID is not used again."]
    pub fn clear_displays(&mut self) -> usize {
        let removed = self.displays.len();
        self.displays.clear();
        removed
    }

    #[doc = "Remove every mark. Return how many marks were removed. The previous state and the machine do not change."]
    pub fn clear_marks(&mut self) -> usize {
        let removed = self.marks.len();
        self.marks.clear();
        removed
    }
}

fn count_word(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {plural}")
    }
}

impl Session {
    #[doc = "Run `clear breaks|b`, `clear watches|w`, `clear displays|d`, `clear marks|m` or `clear all`. It executes no steps, keeps the previous state and shows no displays."]
    pub(crate) fn clear_command(
        &mut self,
        out: &mut impl Write,
        args: &[&str],
    ) -> Result<(), Box<dyn Error>> {
        let breaks = |n| count_word(n, "breakpoint", "breakpoints");
        let watches = |n| count_word(n, "watchpoint", "watchpoints");
        let displays = |n| count_word(n, "display", "displays");
        let marks = |n| count_word(n, "mark", "marks");
        match args {
            ["breaks" | "b"] => writeln!(out, "cleared {}", breaks(self.clear_breaks()))?,
            ["watches" | "w"] => writeln!(out, "cleared {}", watches(self.clear_watches()))?,
            ["displays" | "d"] => writeln!(out, "cleared {}", displays(self.clear_displays()))?,
            ["marks" | "m"] => writeln!(out, "cleared {}", marks(self.clear_marks()))?,
            ["all"] => writeln!(
                out,
                "cleared {}, {}, {}, {}",
                breaks(self.clear_breaks()),
                watches(self.clear_watches()),
                displays(self.clear_displays()),
                marks(self.clear_marks())
            )?,
            [kind] => {
                let expected = "expected breaks, watches, displays, marks or all";
                return Err(format!("invalid clear target '{kind}': {expected}").into());
            }
            _ => {
                return Err(
                    "usage: clear breaks|b | watches|w | displays|d | marks|m | all".into(),
                );
            }
        }
        Ok(())
    }
    #[doc = "Run `disable TARGET` or `enable TARGET` when TARGET is `breaks`, `watches`, `displays` or `all`, and return whether TARGET was one of them. It executes no steps, keeps the previous state and shows no displays."]
    pub(crate) fn toggle_all_command(
        &mut self,
        out: &mut impl Write,
        command: &str,
        target: &str,
    ) -> Result<bool, Box<dyn Error>> {
        let enabled = command == "enable";
        let breaks = |n| count_word(n, "breakpoint", "breakpoints");
        let watches = |n| count_word(n, "watchpoint", "watchpoints");
        let displays = |n| count_word(n, "display", "displays");
        match target {
            "breaks" => {
                let n = self.set_all_breaks_enabled(enabled);
                writeln!(out, "{command}d {}", breaks(n))?;
            }
            "watches" => {
                let n = self.set_all_watches_enabled(enabled);
                writeln!(out, "{command}d {}", watches(n))?;
            }
            "displays" => {
                let n = self.set_all_displays_enabled(enabled);
                writeln!(out, "{command}d {}", displays(n))?;
            }
            "all" => writeln!(
                out,
                "{command}d {}, {}, {}",
                breaks(self.set_all_breaks_enabled(enabled)),
                watches(self.set_all_watches_enabled(enabled)),
                displays(self.set_all_displays_enabled(enabled))
            )?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}
