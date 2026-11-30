//! Each measurement tied to the files it was made from (#276, #278).
//!
//! Two keys, each an FNV-1a hash of files of a design's place-and-route
//! output ([`Kind`]):
//!
//! - The netlist key covers what a gate-level simulation reads of the
//!   design: the post-route netlist and SDF ([`pnr::files::NETLIST`],
//!   [`pnr::files::SDF`]). Every compile of a gate-level simulation bakes
//!   it in, and the testbench prints it (`NETLIST hash=…`) in the log of
//!   each run. The toggle counts of a run's VCD carry it too: they are
//!   counted from the VCD and the netlist's clock network only.
//! - The power key covers every input of the power analysis: the files
//!   of [`PowerInputs`] (what OpenSTA's `report_power` opens, found with
//!   `strace` on a power run, #278, and the netlist and SDF the run's VCD
//!   was simulated on), then the power script's commands. The power
//!   report carries it (`POWER hash=…`).
//!
//! The power step refuses a VCD whose log has another netlist key, and
//! stamps its outputs ([`crate::activity`]). The report step reads each
//! run through [`check`], which refuses a log, report or toggle file
//! without the current key: a new place and route, a new parasitic
//! extraction, a constraint edit, another Liberty set or another power
//! script each change the power key. The tools themselves are not
//! hashed: the OpenROAD binary and its shared libraries, and the system
//! Tcl library and locale files it also opens. The keys tie a run's
//! outputs to the design, not to the run: the gate and windows steps
//! clear a run's power directory before it simulates, so a report of an
//! earlier run does not stay beside a new log.

use crate::design::Gating;
use crate::flow::Flow;
use crate::pnr;
use std::path::{Path, PathBuf};

/// The two keys ([`Kind`]) of a design's current output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    /// [`Kind::Netlist`]: the post-route netlist and SDF.
    pub netlist: u64,
    /// [`Kind::Power`]: every input of the power analysis.
    pub power: u64,
}

/// What a key covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The post-route netlist and SDF.
    Netlist,
    /// Every input of the power analysis ([`PowerInputs`]).
    Power,
}

impl Kind {
    /// The first word of the line that carries the key.
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Netlist => "NETLIST",
            Kind::Power => "POWER",
        }
    }

    const fn what(self) -> &'static str {
        match self {
            Kind::Netlist => "post-route netlist and SDF",
            Kind::Power => "power-analysis inputs (PowerInputs and the power script)",
        }
    }
}

/// The files the power analysis of a run of a design reads, besides the
/// run's VCD, and the netlist and SDF the run simulated. Its fields are
/// the one list of the inputs: [`crate::pnr::power_script`] reads them
/// from here, and [`PowerInputs::files`] hashes every field.
#[derive(Clone, Debug)]
pub struct PowerInputs {
    /// The post-route netlist the run simulated.
    pub netlist: PathBuf,
    /// The post-route SDF the timed run simulated.
    pub sdf: PathBuf,
    /// The routed database (`read_db`).
    pub odb: PathBuf,
    /// The Liberty set (`read_liberty`), in the order read.
    pub libs: Vec<PathBuf>,
    /// The constraints (`read_sdc`).
    pub sdc: PathBuf,
    /// The extracted parasitics (`read_spef`).
    pub spef: PathBuf,
}

impl PowerInputs {
    /// The inputs of design `g` of `flow`.
    pub fn of(flow: &Flow, g: Gating) -> Self {
        let pnr = flow.design_dir(g, "pnr");
        PowerInputs {
            netlist: pnr.join(pnr::files::NETLIST),
            sdf: pnr.join(pnr::files::SDF),
            odb: pnr.join(pnr::files::ODB),
            libs: flow.libs(),
            sdc: pnr.join(pnr::files::SDC),
            spef: pnr.join(pnr::files::SPEF),
        }
    }

    /// Every input file, in a fixed order.
    pub fn files(&self) -> Vec<&Path> {
        let PowerInputs {
            netlist,
            sdf,
            odb,
            libs,
            sdc,
            spef,
        } = self;
        let mut out = vec![netlist.as_path(), sdf, odb];
        out.extend(libs.iter().map(PathBuf::as_path));
        out.extend([sdc.as_path(), spef]);
        out
    }

    /// The power script as it reads these inputs, with the directories
    /// left out (file names only), so that the key of the same files does
    /// not depend on where the work directory is.
    fn script(&self) -> String {
        let name = |p: &Path| PathBuf::from(p.file_name().unwrap_or(p.as_os_str()));
        let bare = PowerInputs {
            netlist: name(&self.netlist),
            sdf: name(&self.sdf),
            odb: name(&self.odb),
            libs: self.libs.iter().map(|l| name(l)).collect(),
            sdc: name(&self.sdc),
            spef: name(&self.spef),
        };
        pnr::power_script(&bare, Path::new("run.vcd"), Path::new(""))
    }

    /// The netlist key: the netlist, then the SDF.
    pub fn netlist_key(&self) -> Result<u64, String> {
        Ok(key(&[read(&self.netlist)?, read(&self.sdf)?]))
    }

    /// The power key: every file, then the power script.
    pub fn key(&self) -> Result<u64, String> {
        let mut parts = Vec::new();
        for p in self.files() {
            parts.push(read(p)?);
        }
        parts.push(self.script().into_bytes());
        Ok(key(&parts))
    }
}

/// FNV-1a (64-bit) over `parts` in order, each preceded by its length,
/// so that moving bytes from one part to the next changes the key.
pub fn key<P: AsRef<[u8]>>(parts: &[P]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        let part = part.as_ref();
        for b in (part.len() as u64).to_le_bytes().iter().chain(part) {
            h = (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// The keys of design `g`'s current output in `flow`.
pub fn current(flow: &Flow, g: Gating) -> Result<Keys, String> {
    let inputs = PowerInputs::of(flow, g);
    Ok(Keys {
        netlist: inputs.netlist_key()?,
        power: inputs.key()?,
    })
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The line that carries `key` of kind `kind`.
pub fn line(kind: Kind, key: u64) -> String {
    format!("{} hash={key:016x}", kind.word())
}

/// The testbench define that bakes the netlist key `key` into a compile.
pub fn define(key: u64) -> String {
    format!("{}=64'h{key:016x}", Kind::Netlist.word())
}

/// The key of kind `kind` a text carries (its first [`line`]), if any.
pub fn of(kind: Kind, text: &str) -> Option<u64> {
    let word = kind.word();
    let hex = text
        .lines()
        .find_map(|l| l.strip_prefix(word)?.strip_prefix(" hash="))?;
    u64::from_str_radix(hex.trim(), 16).ok()
}

/// Whether `line` is a key line of either kind.
pub fn is_line(line: &str) -> bool {
    [Kind::Netlist, Kind::Power]
        .iter()
        .any(|k| of(*k, line).is_some())
}

/// Refuse `text` (the contents of `path`) unless it carries the key of
/// kind `kind` equal to `current`: a measurement made from other files,
/// or made before the key was recorded, does not belong to the flow's
/// current output.
pub fn check(kind: Kind, path: &Path, text: &str, current: u64) -> Result<(), String> {
    let (word, what) = (kind.word(), kind.what());
    match of(kind, text) {
        Some(k) if k == current => Ok(()),
        Some(k) => Err(format!(
            "{}: made on {what} {k:016x}, but the current {what} hash to {current:016x}: run the gate, power and windows steps again",
            path.display()
        )),
        None => Err(format!(
            "{}: carries no {word} hash line, so it cannot be tied to the current {what} {current:016x}: run the gate, power and windows steps again",
            path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_depends_on_every_part_and_their_split() {
        let n: &[u8] = include_bytes!("../tests/data/gated_clock_part.v");
        let k = key(&[n, b"(DELAYFILE)"]);
        assert_eq!(k, key(&[n, b"(DELAYFILE)"]));
        assert_ne!(k, key(&[n, b"(DELAYFILE) "]));
        assert_ne!(k, key(&[&n[1..], b"(DELAYFILE)"]));
        // the same bytes split differently between the parts
        assert_ne!(key(&["ab", "c"]), key(&["a", "bc"]));
        assert_eq!(of(Kind::Netlist, &line(Kind::Netlist, k)), Some(k));
        assert_eq!(of(Kind::Power, &line(Kind::Netlist, k)), None);
        assert!(is_line(&line(Kind::Power, k)) && !is_line("data_nets 3"));
        assert_eq!(define(0xab), "NETLIST=64'h00000000000000ab");
    }

    /// Two real files of the same name with different contents: the
    /// timed and zero-delay power reports of the committed window.
    fn pair() -> (PathBuf, PathBuf) {
        let w = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/netlist_window");
        (
            w.join("sdf").join(crate::activity::POWER),
            w.join("zero").join(crate::activity::POWER),
        )
    }

    /// Each input of the power analysis moves the power key: inputs that
    /// all name one file, and for each input the same inputs with that one
    /// replaced by another file of the same name (so the power script, which
    /// names the files, stays the same). As many Liberty files as the flow
    /// reads.
    #[test]
    fn every_power_input_moves_the_power_key() {
        let (a, b) = pair();
        let base = PowerInputs {
            netlist: a.clone(),
            sdf: a.clone(),
            odb: a.clone(),
            libs: vec![a.clone(); crate::design::LIBS.len()],
            sdc: a.clone(),
            spef: a.clone(),
        };
        let k = base.key().unwrap();
        // the key is every file, then the script: not the files alone
        let mut parts: Vec<Vec<u8>> = base.files().iter().map(|p| read(p).unwrap()).collect();
        assert_ne!(key(&parts), k);
        parts.push(base.script().into_bytes());
        assert_eq!(key(&parts), k);
        let n = base.files().len();
        assert_eq!(n, 6 + crate::design::LIBS.len() - 1);
        for i in 0..n {
            let mut v = base.clone();
            let mut slots: Vec<&mut PathBuf> = vec![&mut v.netlist, &mut v.sdf, &mut v.odb];
            slots.extend(v.libs.iter_mut());
            slots.extend([&mut v.sdc, &mut v.spef]);
            *slots.swap_remove(i) = b.clone();
            assert_eq!(v.script(), base.script());
            assert_ne!(v.key().unwrap(), k, "input {i}: {v:?}");
            // the netlist key covers the netlist and the SDF only
            let moved = v.netlist_key().unwrap() != base.netlist_key().unwrap();
            assert_eq!(moved, i < 2, "input {i}");
        }
    }

    /// Each input of a design is the file of its name in the design's
    /// place-and-route directory, and the Liberty set is the flow's.
    #[test]
    fn the_power_inputs_of_a_design_are_its_files() {
        let flow = Flow::all(
            crate::core::Core::PicoRV32,
            crate::tools::Tools::from_env(),
            PathBuf::from("w"),
        );
        for g in [Gating::Gated, Gating::Ungated] {
            let i = PowerInputs::of(&flow, g);
            let pnr = flow.design_dir(g, "pnr");
            let named = [
                (&i.netlist, pnr::files::NETLIST),
                (&i.sdf, pnr::files::SDF),
                (&i.odb, pnr::files::ODB),
                (&i.sdc, pnr::files::SDC),
                (&i.spef, pnr::files::SPEF),
            ];
            for (path, name) in named {
                assert_eq!(*path, pnr.join(name));
            }
            assert_eq!(i.libs, flow.libs());
        }
    }

    /// The power script reads exactly the inputs, but the netlist and SDF
    /// (which it reads through the VCD), and nothing else.
    #[test]
    fn the_power_script_reads_the_power_inputs() {
        let inputs = PowerInputs {
            netlist: "n.v".into(),
            sdf: "n.sdf".into(),
            odb: "d.odb".into(),
            libs: vec!["a.lib".into(), "b.lib".into()],
            sdc: "c.sdc".into(),
            spef: "p.spef".into(),
        };
        let script = pnr::power_script(&inputs, Path::new("run.vcd"), Path::new("out"));
        let read: Vec<&Path> = script
            .lines()
            .filter(|l| l.starts_with("read_") && !l.starts_with("read_vcd"))
            .filter_map(|l| l.split_whitespace().last().map(Path::new))
            .collect();
        assert_eq!(read, inputs.files()[2..].to_vec());
    }
}
