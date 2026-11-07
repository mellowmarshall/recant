//! The MEM stage: the gate-coupled EXCH/MXOR RAM of #2 §6. An access is a
//! retractive sequence of ramps, one tick each ([`EXCH`], [`MXOR`]):
//! the cell is read by gate coupling into a latch that starts at zero, so
//! no bitline shares charge with a parked cell, and the latch and the
//! address decoder end at zero. Each thread has its own bank and port.

use recant_emu::isa::Instr;

use crate::uop::Uop;

/// One ramp of an access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// Address decode: the word line rises.
    Decode,
    /// Gate-coupled bitline read: the latch takes a copy of the cell.
    Read,
    /// Uncompute the old cell from the copy: the cell goes to zero.
    Uncompute,
    /// Write the new value (rd's copy) into the zero cell; the old value
    /// moves to the result latch.
    Write,
    /// MXOR: the result is rd's copy XOR the read copy.
    XorInto,
    /// Uncompute the read copy against the unchanged cell.
    Unread,
    /// Address un-decode: the word line falls.
    Undecode,
}

/// EXCH: decode, read, uncompute old, write new, un-decode (5 ramps).
pub const EXCH: [Tick; 5] = [
    Tick::Decode,
    Tick::Read,
    Tick::Uncompute,
    Tick::Write,
    Tick::Undecode,
];

/// MXOR: decode, read, XOR into the result, unread, un-decode (5 ramps).
pub const MXOR: [Tick; 5] = [
    Tick::Decode,
    Tick::Read,
    Tick::XorInto,
    Tick::Unread,
    Tick::Undecode,
];

/// The longest access, in ticks: the MEM stage's length is made from it.
pub const MAX_TICKS: u32 = EXCH.len() as u32;

/// The ticks of `i`'s access; empty when `i` makes none.
pub fn sequence(i: Instr) -> &'static [Tick] {
    match i {
        Instr::Exch { .. } => &EXCH,
        Instr::Mxor { .. } => &MXOR,
        _ => &[],
    }
}

/// A bank's port: the decoded word line and the read latch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Port {
    decoded: Option<usize>,
    latch: u32,
}

/// Run `u`'s access on `bank` through `port`; the ticks it took, or what
/// broke the sequence.
pub fn access(bank: &mut [u32], port: &mut Port, u: &mut Uop) -> Result<u32, String> {
    let (Some(addr), Some(&d)) = (u.addr, u.writes.first()) else {
        return Ok(0);
    };
    let vd = u.val(d);
    let seq = sequence(u.ctrl);
    for t in seq {
        let a = port.decoded.unwrap_or(addr);
        match t {
            Tick::Decode if port.decoded.is_some() => return Err("decode on a busy port".into()),
            Tick::Decode => port.decoded = Some(addr),
            _ if port.decoded.is_none() => return Err(format!("{t:?} with no word line")),
            Tick::Read if port.latch != 0 => return Err("read into a charged latch".into()),
            Tick::Read => port.latch ^= bank[a],
            Tick::Uncompute => {
                bank[a] ^= port.latch;
                if bank[a] != 0 {
                    return Err("the old cell does not uncompute to zero".into());
                }
            }
            Tick::Write => {
                bank[a] ^= vd;
                u.results = vec![port.latch];
                port.latch = 0;
            }
            Tick::XorInto => u.results = vec![vd ^ port.latch],
            Tick::Unread => {
                port.latch ^= bank[a];
                if port.latch != 0 {
                    return Err("the read copy does not uncompute to zero".into());
                }
            }
            Tick::Undecode => port.decoded = None,
        }
    }
    match (port.decoded, port.latch, u.results.len()) {
        (None, 0, 1) => Ok(seq.len() as u32),
        (d, l, n) => Err(format!(
            "the access ends with word line {d:?}, latch {l:#x}, {n} results"
        )),
    }
}
