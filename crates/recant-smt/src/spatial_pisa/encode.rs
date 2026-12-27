//! Step the assembled words with the ISA-spec decoder and path encoder.
//! Spatial EXCH addresses are constants, so a sparse map of individual
//! BV32 terms represents RAM exactly in QF_BV. All absent words are zero.

use super::{Translation, rings::Rings};
use crate::pisa::{Image, Mach, PisaError, Why, run_hooked};
use crate::pisa_decode::decode;
use crate::pisa_hook::{At, Hook};
use crate::pisa_word::{Val, Words};
use crate::smtlib::{and, eq, or};
use crate::spatial_prog::encode::{Encoding, Tokens, Trace};
use recant_backend::spatial::{LoweredSpatialPisa, SpatialMemoryMap};
use recant_mir::ir::Dir;
use std::collections::BTreeMap;
use std::ops::Range;

fn zeroed() -> Mach {
    Mach::new(0, vec![Val::C(0); 32])
}

fn load<K: Ord>(
    machine: &mut Mach,
    ranges: &BTreeMap<K, Range<usize>>,
    values: &BTreeMap<K, Vec<String>>,
) -> Result<(), String> {
    if ranges.keys().ne(values.keys()) {
        return Err("spatial word ranges changed identity".into());
    }
    for (id, range) in ranges {
        if range.len() != values[id].len() {
            return Err("spatial word ranges changed size".into());
        }
        for (addr, word) in range.clone().zip(&values[id]) {
            machine.mem.insert(addr as u32, Val::T(word.clone()));
        }
    }
    Ok(())
}

fn entry(map: &SpatialMemoryMap, mir: &Encoding, tokens: &Tokens) -> Result<Mach, String> {
    let mut start = zeroed();
    load(&mut start, &map.regions, &mir.inputs)?;
    for (id, words) in tokens {
        let range = map.channels.get(id).ok_or("missing resident FIFO")?;
        if range.len() < words.len() {
            return Err("resident marking exceeds image capacity".into());
        }
        for (addr, word) in range.clone().zip(words) {
            start.mem.insert(addr as u32, Val::T(word.clone()));
        }
    }
    Ok(start)
}

fn expected(map: &SpatialMemoryMap, rings: &Rings, trace: &Trace) -> Result<Mach, String> {
    let mut end = zeroed();
    load(&mut end, &map.regions, &trace.registers)?;
    load(&mut end, &map.receipts, &trace.committed)?;
    let resident = trace.resident();
    if map.channels.keys().ne(resident.keys()) {
        return Err("FIFO identity changed".into());
    }
    for (id, words) in resident {
        let ring = &rings.end[&id];
        if ring.len != words.len() {
            return Err("FIFO occupancy changed".into());
        }
        for (offset, word) in words.into_iter().enumerate() {
            end.mem.insert(ring.slot(offset) as u32, Val::T(word));
        }
    }
    Ok(end)
}

/// Program words are immutable. The encoder carries direction separately.
/// Compare all registers, flags and the union of RAM supports, including
/// slots absent on the reference side and every touched scratch word.
fn same(actual: &Mach, reference: &Mach) -> String {
    let mut checks = vec![(actual.br == reference.br).to_string()];
    for (x, y) in actual.regs.iter().zip(&reference.regs) {
        checks.push(eq(&x.term(), &y.term()));
    }
    for (x, y) in actual.park.iter().zip(&reference.park) {
        checks.push(eq(x, y));
    }
    for &addr in actual
        .mem
        .keys()
        .chain(reference.mem.keys().filter(|a| !actual.mem.contains_key(a)))
    {
        checks.push(eq(&actual.word(addr).term(), &reference.word(addr).term()));
    }
    and(&checks)
}

/// The backend emits a straight-line stream. Record the actual channel
/// exchanges on that stream, independent of address synthesis or scratch
/// register choice. A backward cut at PC zero precedes the next fetch.
struct Exchanges<'a> {
    image: &'a LoweredSpatialPisa,
    dir: Dir,
    slots: Vec<usize>,
}

impl Hook for Exchanges<'_> {
    fn at(&mut self, _: &mut Words, _: &str, m: &Mach, _: bool) -> Result<At, PisaError> {
        if self.dir == Dir::Backward && m.pc == u32::MAX && m.br == 0 {
            return Ok(At::Cut);
        }
        if let Some(&word) = self.image.words.get(m.pc as usize) {
            let i = decode(word).map_err(PisaError::Spec)?;
            if i.name == "IExch"
                && let Val::C(a) = m.reg(i.field("a").map_err(PisaError::Spec)?)
                && self
                    .image
                    .memory()
                    .channels
                    .values()
                    .any(|s| s.contains(&(a as usize)))
            {
                self.slots.push(a as usize);
            }
        }
        Ok(At::Step)
    }
}

pub(super) struct Execution {
    pub halted: String,
    pub null: String,
    pub matches: String,
    pub restored: String,
}

pub(super) fn encode(
    t: &Translation<'_>,
    mir: &mut Encoding,
    tokens: &Tokens,
    reverse: Option<&LoweredSpatialPisa>,
) -> Result<Execution, String> {
    let map = t.image.memory();
    let start = entry(map, mir, tokens)?;
    let rings = Rings::new(t)?;
    let end = expected(map, &rings, &mir.output)?;
    let image = Image {
        prog: &t.image.words,
        mem: map.words,
        free: &[],
    };
    let mut forward = Exchanges {
        image: &t.image,
        dir: Dir::Forward,
        slots: Vec::new(),
    };
    let script = &mut mir.script;
    script.comment("PISA-T fstep");
    let stops = run_hooked(
        &mut Words::new(script),
        image,
        Dir::Forward,
        vec![("true".into(), start.clone())],
        &mut forward,
    )
    .map_err(|e| e.to_string())?
    .stops;
    let mut null = Vec::new();
    let mut halted = Vec::new();
    let mut matches = Vec::new();
    let mut starts = Vec::new();
    for stop in stops {
        match stop.why {
            Why::TNull => null.push(stop.guard),
            Why::THalt if stop.m.pc as usize + 1 == image.prog.len() => {
                halted.push(stop.guard.clone());
                matches.push(and(&[stop.guard.clone(), same(&stop.m, &end)]));
                starts.push((stop.guard, stop.m));
            }
            _ => {}
        }
    }
    let mut restored = Vec::new();
    if let Some(reverse) = reverse {
        script.comment("PISA-T bstep from HALT");
        let mut backward = Exchanges {
            image: reverse,
            dir: Dir::Backward,
            slots: Vec::new(),
        };
        let image = Image {
            prog: &reverse.words,
            ..image
        };
        let back = run_hooked(
            &mut Words::new(script),
            image,
            Dir::Backward,
            starts,
            &mut backward,
        )
        .map_err(|e| e.to_string())?;
        let cursors = !map.receipts.is_empty() || rings.restored(&forward.slots, &backward.slots);
        for cut in back.cuts {
            restored.push(and(&[
                cut.guard,
                (cut.m.pc == start.pc && cursors).to_string(),
                same(&cut.m, &start),
            ]));
        }
    }
    Ok(Execution {
        halted: or(&halted),
        null: or(&null),
        matches: or(&matches),
        restored: or(&restored),
    })
}
