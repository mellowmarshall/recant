//! Each measurement tied to the netlist it was made on (#276).
//!
//! The netlist key of a design is the FNV-1a hash of its post-route
//! netlist and SDF (the `pnr` step's [`pnr::files::NETLIST`] and
//! [`pnr::files::SDF`]): a new place and route changes it. Every compile
//! of a gate-level simulation bakes the key in, and the testbench prints
//! it (`NETLIST hash=…`) in the log of each run; the power step refuses a
//! VCD whose log has another key, and stamps the same line at the top of
//! the power report and of the toggle counts ([`crate::activity`]). The
//! report step reads each run through [`check`], which refuses a log,
//! report or toggle file without the current key. The key does not cover
//! the routed database, parasitics and constraints the power analysis
//! also reads (`final.{odb,spef,sdc}`): the `pnr` step writes them with
//! the netlist and SDF, but a parasitic extraction or constraint edit on
//! its own would not change the key.

use crate::design::Gating;
use crate::flow::Flow;
use crate::pnr;
use std::path::Path;

/// The first word of the line that carries the key.
pub const WORD: &str = "NETLIST";

/// FNV-1a (64-bit) over the netlist and then the SDF, each preceded by
/// its length, so that moving bytes from one file to the other changes
/// the key.
pub fn key(netlist: &[u8], sdf: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [netlist, sdf] {
        for b in (part.len() as u64).to_le_bytes().iter().chain(part) {
            h = (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// The key of design `g`'s current place-and-route output in `flow`.
pub fn current(flow: &Flow, g: Gating) -> Result<u64, String> {
    let pnr = flow.design_dir(g, "pnr");
    let read = |name: &str| {
        let p = pnr.join(name);
        std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
    };
    Ok(key(&read(pnr::files::NETLIST)?, &read(pnr::files::SDF)?))
}

/// The line that carries `key`, as the testbench prints it.
pub fn line(key: u64) -> String {
    format!("{WORD} hash={key:016x}")
}

/// The testbench define that bakes `key` into a compile.
pub fn define(key: u64) -> String {
    format!("{WORD}=64'h{key:016x}")
}

/// The key a text carries (its first [`line`]), if any.
pub fn of(text: &str) -> Option<u64> {
    let l = text.lines().find(|l| l.starts_with(WORD))?;
    let hex = l.strip_prefix(WORD)?.trim().strip_prefix("hash=")?;
    u64::from_str_radix(hex, 16).ok()
}

/// Refuse `text` (the contents of `path`) unless it carries the key
/// `current`: a measurement made on another netlist, or made before the
/// key was recorded, does not belong to the flow's current output.
pub fn check(path: &Path, text: &str, current: u64) -> Result<(), String> {
    match of(text) {
        Some(k) if k == current => Ok(()),
        Some(k) => Err(format!(
            "{}: made on netlist {k:016x}, but the current post-route netlist and SDF hash to {current:016x} (a new place and route?): run the gate, power and windows steps again",
            path.display()
        )),
        None => Err(format!(
            "{}: carries no {WORD} hash line, so it cannot be tied to the current post-route netlist {current:016x}: run the gate, power and windows steps again",
            path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_depends_on_both_files_and_their_split() {
        let n = include_bytes!("../tests/data/gated_clock_part.v");
        let k = key(n, b"(DELAYFILE)");
        assert_eq!(k, key(n, b"(DELAYFILE)"));
        assert_ne!(k, key(n, b"(DELAYFILE) "));
        assert_ne!(k, key(&n[1..], b"(DELAYFILE)"));
        // the same bytes split differently between the two files
        assert_ne!(key(b"ab", b"c"), key(b"a", b"bc"));
        assert_eq!(of(&line(k)), Some(k));
        assert_eq!(define(0xab), "NETLIST=64'h00000000000000ab");
    }
}
