//! Architectural state comparison helpers for [`crate::trace_diff`].

use crate::code::Code;
use crate::machine::{Dir, Machine, Trap};
use crate::step::step;
use crate::step_slow::{FastStep, parked_mask, step_entry};
use crate::trace_diff::DiffField;

pub(crate) struct CompareMask<'a> {
    pub(crate) compare_pc_br: bool,
    pub(crate) compare_dir: bool,
    pub(crate) arch_regs: Option<&'a [usize]>,
    pub(crate) arch_mem_len: Option<usize>,
    pub(crate) max_fields: usize,
}

fn push_diff(out: &mut Vec<DiffField>, truncated: &mut bool, cap: usize, field: DiffField) {
    if out.len() < cap {
        out.push(field);
    } else {
        *truncated = true;
    }
}

pub(crate) fn compare_machines(
    left: &Machine,
    left_trap: Option<Trap>,
    right: &Machine,
    right_trap: Option<Trap>,
    mask: &CompareMask<'_>,
) -> (Vec<DiffField>, bool) {
    let mut diffs = Vec::new();
    let mut truncated = false;
    let cap = mask.max_fields.max(1);

    if left_trap != right_trap {
        push_diff(
            &mut diffs,
            &mut truncated,
            cap,
            DiffField::Trap {
                left: left_trap,
                right: right_trap,
            },
        );
    }
    if mask.compare_pc_br {
        if left.pc != right.pc {
            push_diff(
                &mut diffs,
                &mut truncated,
                cap,
                DiffField::Pc {
                    left: left.pc,
                    right: right.pc,
                },
            );
        }
        if left.br != right.br {
            push_diff(
                &mut diffs,
                &mut truncated,
                cap,
                DiffField::Br {
                    left: left.br,
                    right: right.br,
                },
            );
        }
    }
    if mask.compare_dir && left.dir != right.dir {
        push_diff(
            &mut diffs,
            &mut truncated,
            cap,
            DiffField::Dir {
                left: left.dir,
                right: right.dir,
            },
        );
    }

    match mask.arch_regs {
        Some(indices) => {
            let mut reg_len_reported = false;
            let mut park_len_reported = false;
            for &idx in indices {
                match (left.regs.get(idx), right.regs.get(idx)) {
                    (Some(&lv), Some(&rv)) => {
                        if lv != rv {
                            push_diff(
                                &mut diffs,
                                &mut truncated,
                                cap,
                                DiffField::Reg {
                                    index: idx,
                                    left: lv,
                                    right: rv,
                                },
                            );
                        }
                    }
                    _ => {
                        if !reg_len_reported {
                            reg_len_reported = true;
                            push_diff(
                                &mut diffs,
                                &mut truncated,
                                cap,
                                DiffField::RegLen {
                                    left: left.regs.len(),
                                    right: right.regs.len(),
                                },
                            );
                        }
                    }
                }
                match (left.park.get(idx), right.park.get(idx)) {
                    (Some(&lp), Some(&rp)) => {
                        if lp != rp {
                            push_diff(
                                &mut diffs,
                                &mut truncated,
                                cap,
                                DiffField::Park {
                                    index: idx,
                                    left: lp,
                                    right: rp,
                                },
                            );
                        }
                    }
                    _ => {
                        if !park_len_reported {
                            park_len_reported = true;
                            push_diff(
                                &mut diffs,
                                &mut truncated,
                                cap,
                                DiffField::ParkLen {
                                    left: left.park.len(),
                                    right: right.park.len(),
                                },
                            );
                        }
                    }
                }
            }
        }
        None => {
            if left.regs.len() != right.regs.len() {
                push_diff(
                    &mut diffs,
                    &mut truncated,
                    cap,
                    DiffField::RegLen {
                        left: left.regs.len(),
                        right: right.regs.len(),
                    },
                );
            }
            for (index, (&lv, &rv)) in left.regs.iter().zip(&right.regs).enumerate() {
                if lv != rv {
                    push_diff(
                        &mut diffs,
                        &mut truncated,
                        cap,
                        DiffField::Reg {
                            index,
                            left: lv,
                            right: rv,
                        },
                    );
                }
            }
            if left.park.len() != right.park.len() {
                push_diff(
                    &mut diffs,
                    &mut truncated,
                    cap,
                    DiffField::ParkLen {
                        left: left.park.len(),
                        right: right.park.len(),
                    },
                );
            }
            for (index, (&lp, &rp)) in left.park.iter().zip(&right.park).enumerate() {
                if lp != rp {
                    push_diff(
                        &mut diffs,
                        &mut truncated,
                        cap,
                        DiffField::Park {
                            index,
                            left: lp,
                            right: rp,
                        },
                    );
                }
            }
        }
    }

    match mask.arch_mem_len {
        Some(len) => {
            let shared_len = len.min(left.mem.len()).min(right.mem.len());
            if left.mem.len() < len || right.mem.len() < len {
                push_diff(
                    &mut diffs,
                    &mut truncated,
                    cap,
                    DiffField::MemLen {
                        left: left.mem.len(),
                        right: right.mem.len(),
                    },
                );
            }
            for addr in 0..shared_len {
                if left.mem[addr] != right.mem[addr] {
                    push_diff(
                        &mut diffs,
                        &mut truncated,
                        cap,
                        DiffField::Mem {
                            addr,
                            left: left.mem[addr],
                            right: right.mem[addr],
                        },
                    );
                }
            }
        }
        None => {
            if left.mem.len() != right.mem.len() {
                push_diff(
                    &mut diffs,
                    &mut truncated,
                    cap,
                    DiffField::MemLen {
                        left: left.mem.len(),
                        right: right.mem.len(),
                    },
                );
            }
            for (addr, (&lv, &rv)) in left.mem.iter().zip(&right.mem).enumerate() {
                if lv != rv {
                    push_diff(
                        &mut diffs,
                        &mut truncated,
                        cap,
                        DiffField::Mem {
                            addr,
                            left: lv,
                            right: rv,
                        },
                    );
                }
            }
        }
    }

    if left.input != right.input {
        push_diff(
            &mut diffs,
            &mut truncated,
            cap,
            DiffField::Input {
                left_len: left.input.len(),
                right_len: right.input.len(),
            },
        );
    }

    let out_max = left.output.len().max(right.output.len());
    for index in 0..out_max {
        let lv = left.output.get(index).copied();
        let rv = right.output.get(index).copied();
        if lv != rv {
            push_diff(
                &mut diffs,
                &mut truncated,
                cap,
                DiffField::Output {
                    index,
                    left: lv,
                    right: rv,
                },
            );
        }
    }

    (diffs, truncated)
}

pub(crate) fn step_one(m: &mut Machine, code: Option<&Code>) -> Option<Trap> {
    if m.regs.len() == 32
        && m.park.len() == 32
        && m.regs[0] == 0
        && let Some(c) = code
        && c.is_of_prog(&m.prog)
    {
        let mut parked = parked_mask(&m.park);
        let (Ok(regs), Ok(park)) = (
            <&mut [u32; 32]>::try_from(m.regs.as_mut_slice()),
            <&mut [u32; 32]>::try_from(m.park.as_mut_slice()),
        ) else {
            return step(m).err();
        };
        let mut s = FastStep {
            pc: &mut m.pc,
            br: &mut m.br,
            regs,
            park,
            parked: &mut parked,
            mem: &mut m.mem,
            input: &mut m.input,
            output: &mut m.output,
        };
        let res = match m.dir {
            Dir::Forward => step_entry::<false>(c.entries(), &mut s),
            Dir::Backward => step_entry::<true>(c.entries(), &mut s),
        };
        return res.err();
    }
    step(m).err()
}

pub(crate) fn compute_speedup(left_steps: u64, right_steps: u64) -> f64 {
    if left_steps == 0 && right_steps == 0 {
        return 1.0;
    }
    if right_steps == 0 {
        return 0.0;
    }
    let ratio = (left_steps as f64) / (right_steps as f64);
    if ratio.is_finite() { ratio } else { 0.0 }
}
