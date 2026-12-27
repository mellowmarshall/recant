#![doc = "Banked word programs on the same calendar, channels and checkpoints as array plans."]

use crate::array::State;
use crate::gals_channel::Channel;
use crate::gals_exec::{Dir, GalsError, IslandStats};
use crate::gals_island::{Core, Tick, preflight};
use crate::op::NREGS;
use std::sync::Arc;

/// Addresses are dense after validation. A forward inverse trace has its
/// physical link oriented from the actual pusher to the actual popper.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Move {
    Push(usize),
    Pop(usize),
    Export(usize),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Slot {
    Transfer {
        link: usize,
        bits: u16,
        peer_ps: u64,
        action: Move,
    },
    Add(usize, u32),
    Xor(usize, usize),
    Swap(usize, usize),
    Rotate(usize, u32),
}

pub(crate) struct RegionImage {
    pub(crate) programs: Vec<RegionPlan>,
    pub(crate) resident: Vec<Vec<u32>>,
    pub(crate) widths: Vec<u16>,
}

pub(crate) struct RegionPlan {
    pub(crate) slots: Arc<[Slot]>,
    pub(crate) ports: usize,
    pub(crate) registers: Vec<u32>,
}

impl RegionPlan {
    pub(crate) fn instantiate(&self) -> impl Core + 'static {
        let mut regs = vec![[0; NREGS]; self.registers.len().div_ceil(NREGS)];
        regs.as_flattened_mut()[..self.registers.len()].copy_from_slice(&self.registers);
        Region {
            state: State {
                regs,
                latches: Vec::new(),
                inputs: Vec::new(),
                outputs: vec![Vec::new(); self.ports],
                cycle: 0,
            },
            slots: self.slots.clone(),
            forward: 0,
            backward: 0,
        }
    }
}

struct Region {
    state: State,
    slots: Arc<[Slot]>,
    forward: u128,
    backward: u128,
}

impl Core for Region {
    fn state(&self) -> &State {
        &self.state
    }

    fn total_ops(&self, dir: Dir) -> u128 {
        match dir {
            Dir::Forward => self.forward,
            Dir::Backward => self.backward,
        }
    }

    fn halted(&self, dir: Dir) -> bool {
        match dir {
            Dir::Forward => self.state.cycle as usize == self.slots.len(),
            Dir::Backward => self.state.cycle == 0,
        }
    }

    fn tick(
        &mut self,
        dir: Dir,
        now: u128,
        links: &mut [Channel],
        stats: &mut IslandStats,
    ) -> Result<Tick, GalsError> {
        let forward = dir == Dir::Forward;
        let pc = self.state.cycle as usize - usize::from(!forward);
        let regs = self.state.regs.as_flattened_mut();
        let mut tick = Tick::Progress;
        match self.slots[pc] {
            Slot::Add(reg, imm) => {
                regs[reg] = if forward {
                    regs[reg].wrapping_add(imm)
                } else {
                    regs[reg].wrapping_sub(imm)
                }
            }
            Slot::Rotate(reg, bits) => {
                regs[reg] = if forward {
                    regs[reg].rotate_left(bits)
                } else {
                    regs[reg].rotate_right(bits)
                }
            }
            Slot::Xor(dst, src) => regs[dst] ^= regs[src],
            Slot::Swap(a, b) => regs.swap(a, b),
            Slot::Transfer {
                link,
                bits,
                peer_ps,
                action,
            } => {
                let channel = &mut links[link];
                let sending = matches!(action, Move::Push(_)) == forward;
                let incoming = match preflight(channel, dir, now, sending, stats) {
                    Ok(word) => word,
                    Err(stall) => return Ok(stall),
                };
                if sending {
                    let word = match action {
                        Move::Push(r) | Move::Pop(r) => regs[r],
                        Move::Export(p) => *self.state.outputs[p]
                            .last()
                            .ok_or(GalsError::Invalid("empty export"))?,
                    };
                    if u32::BITS - word.leading_zeros() > u32::from(bits) {
                        return Err(GalsError::Invalid("channel word overflow"));
                    }
                    match action {
                        Move::Push(r) | Move::Pop(r) => regs[r] = 0,
                        Move::Export(p) => {
                            self.state.outputs[p].pop();
                        }
                    }
                    channel.send(dir, now, word, peer_ps);
                } else {
                    let word = incoming.expect("ready channel");
                    match action {
                        Move::Push(r) | Move::Pop(r) => {
                            if regs[r] != 0 {
                                return Err(GalsError::Invalid("nonzero receive target"));
                            }
                            regs[r] = word;
                        }
                        Move::Export(p) => {
                            self.state.outputs[p].push(word);
                            tick = Tick::Export(p);
                        }
                    }
                    channel.recv(dir);
                }
            }
        }
        if forward {
            self.state.cycle += 1;
            self.forward += 1;
        } else {
            self.state.cycle -= 1;
            self.backward += 1;
        }
        stats.active_ticks += 1;
        Ok(tick)
    }
}
