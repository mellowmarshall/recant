use crate::code::{Code, Entry};
use crate::machine::{Dir, Machine, Res};
use crate::step_slow::{FastStep, parked_mask, step_entry, step_word};
use crate::vm_exec::{FastExit, run_unparked};
use crate::vm_ir::{MAX_FUSED_STEPS, NO_IP};

const WARMUP_STEPS: u64 = 32;

fn run_dir<const BACK: bool>(n: u64, mut m: Machine, code: &Code) -> (Res, u64) {
    if n == 0 {
        return (Res::Run(m), 0);
    }
    let mut regs = [0u32; 32];
    regs[1..].copy_from_slice(&m.regs[1..]);
    let mut park = [0u32; 32];
    park.copy_from_slice(&m.park);
    let mut parked = parked_mask(&park);
    let mut pc = m.pc;
    let mut br = m.br;
    let compiled = if BACK { code.bwd() } else { code.fwd() };
    let words = code.words();
    let mut rem = n;
    let mut trap = None;
    while rem > 0 {
        if br == 0 && parked == 0 && rem >= MAX_FUSED_STEPS {
            let ip = compiled.pc_to_ip.get(pc as usize).copied().unwrap_or(NO_IP);
            if ip != NO_IP {
                match run_unparked(compiled, ip as usize, &mut regs, &mut m.mem, rem) {
                    FastExit::Done(new_pc, new_rem) => {
                        pc = new_pc;
                        rem = new_rem;
                        continue;
                    }
                    FastExit::Slow(new_pc, new_rem) => {
                        pc = new_pc;
                        rem = new_rem;
                    }
                    FastExit::Trap(t, new_pc, new_rem) => {
                        pc = new_pc;
                        trap = Some((t, n - new_rem + 1));
                        break;
                    }
                }
            }
        }
        if parked != 0 {
            let entries = code.entries();
            let mut s = FastStep {
                pc: &mut pc,
                br: &mut br,
                regs: &mut regs,
                park: &mut park,
                parked: &mut parked,
                mem: &mut m.mem,
                input: &mut m.input,
                output: &mut m.output,
            };
            while rem > 0 && *s.parked != 0 {
                if let Err(t) = step_entry::<BACK>(entries, &mut s) {
                    trap = Some((t, n - rem + 1));
                    break;
                }
                rem -= 1;
            }
            if trap.is_some() {
                break;
            }
            continue;
        }
        let mut s = FastStep {
            pc: &mut pc,
            br: &mut br,
            regs: &mut regs,
            park: &mut park,
            parked: &mut parked,
            mem: &mut m.mem,
            input: &mut m.input,
            output: &mut m.output,
        };
        if let Err(t) = step_word::<BACK>(words, &mut s) {
            trap = Some((t, n - rem + 1));
            break;
        }
        rem -= 1;
    }
    m.pc = pc;
    m.br = br;
    m.regs[1..].copy_from_slice(&regs[1..]);
    m.park.copy_from_slice(&park);
    match trap {
        Some((t, steps)) => (Res::Stop(t, m), steps),
        None => (Res::Run(m), n),
    }
}

fn run_warmup<const BACK: bool>(n: u64, mut m: Machine) -> (Res, u64) {
    if n == 0 {
        return (Res::Run(m), 0);
    }
    let warm = n.min(WARMUP_STEPS);
    let mut regs = [0u32; 32];
    regs[1..].copy_from_slice(&m.regs[1..]);
    let mut park = [0u32; 32];
    park.copy_from_slice(&m.park);
    let mut parked = parked_mask(&park);
    let mut pc = m.pc;
    let mut br = m.br;
    let trap = {
        let mut s = FastStep {
            pc: &mut pc,
            br: &mut br,
            regs: &mut regs,
            park: &mut park,
            parked: &mut parked,
            mem: &mut m.mem,
            input: &mut m.input,
            output: &mut m.output,
        };
        let mut stopped = None;
        for i in 0..warm {
            if let Err(t) = step_word::<BACK>(&m.prog, &mut s) {
                stopped = Some((t, i + 1));
                break;
            }
        }
        stopped
    };
    m.pc = pc;
    m.br = br;
    m.regs[1..].copy_from_slice(&regs[1..]);
    m.park.copy_from_slice(&park);
    if let Some((t, steps)) = trap {
        return (Res::Stop(t, m), steps);
    }
    if warm == n {
        return (Res::Run(m), n);
    }
    let code = Code::from_prog(&m.prog);
    let (res, rest) = run_dir::<BACK>(n - warm, m, &code);
    (res, warm + rest)
}

fn run_seen_fast<const BACK: bool>(
    n: u64,
    mut m: Machine,
    entries: &[Entry],
    mut seen: impl FnMut(&Machine),
) -> Res {
    let mut parked = parked_mask(&m.park);
    for i in 0..n {
        seen(&m);
        let (Ok(regs), Ok(park)) = (
            <&mut [u32; 32]>::try_from(m.regs.as_mut_slice()),
            <&mut [u32; 32]>::try_from(m.park.as_mut_slice()),
        ) else {
            unreachable!()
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
        if let Err(t) = step_entry::<BACK>(entries, &mut s) {
            recant_meter::charge(recant_meter::Unit::Emu, i + 1);
            return Res::Stop(t, m);
        }
    }
    recant_meter::charge(recant_meter::Unit::Emu, n);
    Res::Run(m)
}

pub(crate) fn run_quiet_counted(n: u64, m: Machine, code: &Code) -> (Res, u64) {
    match m.dir {
        Dir::Forward => run_dir::<false>(n, m, code),
        Dir::Backward => run_dir::<true>(n, m, code),
    }
}

pub(crate) fn run_warmup_counted(n: u64, m: Machine) -> (Res, u64) {
    match m.dir {
        Dir::Forward => run_warmup::<false>(n, m),
        Dir::Backward => run_warmup::<true>(n, m),
    }
}

pub(crate) fn run_seen(n: u64, m: Machine, code: &Code, seen: impl FnMut(&Machine)) -> Res {
    if n == 0 {
        return Res::Run(m);
    }
    let entries = code.entries();
    match m.dir {
        Dir::Forward => run_seen_fast::<false>(n, m, entries, seen),
        Dir::Backward => run_seen_fast::<true>(n, m, entries, seen),
    }
}
