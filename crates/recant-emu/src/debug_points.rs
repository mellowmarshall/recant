use crate::debug::{Session, Watch};
use crate::debug_cond::Cond;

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
}
