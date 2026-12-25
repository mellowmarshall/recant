//! Low-level PISA-T emulator snapshot and bounded frame capture for
//! `trace_run`.

use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::{LIVE, Machine};
use recant_emu::trace::step_pc;

use crate::charge_run::{Charge, LIMIT};

pub(crate) struct RawFrame {
    pub(crate) dir_step: usize,
    pub(crate) pc: u32,
    pub(crate) exec_pc: Option<u32>,
    pub(crate) br: i32,
    pub(crate) all_regs: Vec<(u32, Charge)>,
    pub(crate) mem: Vec<(usize, u32)>,
    pub(crate) note: String,
}

pub(crate) struct DirCapture {
    pub(crate) frames: Vec<RawFrame>,
    pub(crate) total: usize,
    pub(crate) truncated: bool,
    pub(crate) outcome: Outcome,
}

fn snapshot(
    m: &Machine,
    dir_step: usize,
    prog_len: usize,
    note: String,
) -> Result<RawFrame, String> {
    let mut all_regs = Vec::with_capacity(m.regs.len());
    for (r, &w) in m.regs.iter().enumerate() {
        let charge = Charge::of(m, r)?;
        all_regs.push((w, charge));
    }
    let epc = step_pc(m);
    let exec_pc = ((epc as usize) < prog_len).then_some(epc);
    let mem: Vec<(usize, u32)> = m
        .mem
        .iter()
        .enumerate()
        .filter(|(_, w)| **w != 0)
        .map(|(a, w)| (a, *w))
        .collect();
    Ok(RawFrame {
        dir_step,
        pc: m.pc,
        exec_pc,
        br: m.br as i32,
        all_regs,
        mem,
        note,
    })
}

#[derive(Default)]
struct OverflowBuf {
    step: usize,
    pc: u32,
    exec_pc: Option<u32>,
    br: i32,
    regs: Vec<u32>,
    park: Vec<u32>,
    mem: Vec<u32>,
    has_value: bool,
}

impl OverflowBuf {
    fn record(&mut self, m: &Machine, step: usize, prog_len: usize) {
        self.step = step;
        self.pc = m.pc;
        let epc = step_pc(m);
        self.exec_pc = ((epc as usize) < prog_len).then_some(epc);
        self.br = m.br as i32;
        self.regs.clear();
        self.regs.extend_from_slice(&m.regs);
        self.park.clear();
        self.park.extend_from_slice(&m.park);
        self.mem.clear();
        self.mem.extend_from_slice(&m.mem);
        self.has_value = true;
    }

    fn into_frame(self, note: String) -> Result<RawFrame, String> {
        let mut all_regs = Vec::with_capacity(self.regs.len());
        for (r, &w) in self.regs.iter().enumerate() {
            let pf = self.park.get(r).copied().unwrap_or(LIVE);
            all_regs.push((w, Charge::from_parts(r, w, pf)?));
        }
        let mem = self
            .mem
            .into_iter()
            .enumerate()
            .filter(|(_, w)| *w != 0)
            .collect();
        Ok(RawFrame {
            dir_step: self.step,
            pc: self.pc,
            exec_pc: self.exec_pc,
            br: self.br,
            all_regs,
            mem,
            note,
        })
    }
}

pub(crate) fn capture_dir(
    compiled: &Compiled,
    initial: Machine,
    cap: usize,
    prog_len: usize,
) -> Result<DirCapture, String> {
    let mut frames = Vec::with_capacity(cap.min(256));
    let mut overflow = OverflowBuf::default();
    let mut total = 0usize;
    let mut bad = None;
    let head_keep = cap.saturating_sub(1);

    let outcome = compiled.run_seen(initial, LIMIT, |m| {
        if bad.is_some() {
            return;
        }
        let step_no = total;
        total += 1;
        if frames.len() < head_keep {
            match snapshot(m, step_no, prog_len, String::new()) {
                Ok(rf) => frames.push(rf),
                Err(e) => bad = Some(e),
            }
        } else {
            overflow.record(m, step_no, prog_len);
        }
    });
    if let Some(e) = bad {
        return Err(e);
    }

    let truncated = total > cap;
    if overflow.has_value {
        let note = if truncated {
            format!("Truncated: kept first {head_keep} of {total} steps + final")
        } else {
            String::new()
        };
        frames.push(overflow.into_frame(note)?);
    }

    Ok(DirCapture {
        frames,
        total,
        truncated,
        outcome,
    })
}
