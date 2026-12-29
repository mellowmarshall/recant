use crate::{
    Result,
    circuit::{self, Bit, Circuit},
};
use std::{fs, path::Path};

fn node(c: &mut Circuit, name: &str) -> Result<usize> {
    if name.len() > 64
        || name == "vclamp"
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("invalid external node".into());
    }
    let i = c.node(name.into());
    if (4..12).contains(&i) {
        return Err("connect external phase loads to s0 through s3".into());
    }
    Ok(i)
}

pub fn read(path: &Path) -> Result<Circuit> {
    let text = fs::read_to_string(path)
        .map_err(|e| e.to_string())?
        .to_ascii_lowercase();
    let mut lines = text.lines();
    let title: Vec<_> = lines.next().unwrap_or("").split_whitespace().collect();
    let ["*", "pss", vdd, hz, orbit] = title.as_slice() else {
        return Err("expected * pss VDD HZ ORBIT".into());
    };
    let vdd = vdd.parse().map_err(|_| "invalid supply")?;
    let hz = hz.parse().map_err(|_| "invalid frequency")?;
    let orbit = orbit.parse().map_err(|_| "invalid orbit")?;
    if !(0.1..=2.).contains(&vdd) || !(1.0..=1e10).contains(&hz) || !(1..=48).contains(&orbit) {
        return Err("external supply, frequency or orbit out of range".into());
    }
    let mut c = Circuit::new(vdd, hz, 0., orbit);
    let mut devices = std::collections::HashSet::new();
    for line in lines {
        let words = line.split_whitespace().collect::<Vec<_>>();
        let Some(&id) = words.first() else {
            continue;
        };
        if id != "*" && !devices.insert(id) {
            return Err("duplicate element".into());
        }
        match words.as_slice() {
            ["*", "bit", a, b, phase, word] => {
                let phase: usize = phase.parse().map_err(|_| "invalid bit phase")?;
                if phase > 3
                    || word.len() != orbit
                    || !word.bytes().all(|x| matches!(x, b'0' | b'1'))
                {
                    return Err("expected a phase in 0..3 and one binary value per cycle".into());
                }
                let pair = [node(&mut c, a)?, node(&mut c, b)?];
                if pair[0] == pair[1] || pair.iter().any(|i| *i < 16) {
                    return Err("expected two distinct internal bit rails".into());
                }
                c.bits.push(Bit {
                    pair,
                    phase,
                    values: word.bytes().map(|x| (x - b'0') as usize).collect(),
                });
            }
            [_, d, g, s, body, model] if id.starts_with('m') => {
                let model = match (*model, *body) {
                    ("pass", "0") => circuit::DRIVE,
                    ("keeper", "0") if *s == "0" => circuit::KEEP,
                    ("clamp", "0") if *s == "0" => circuit::WEAK,
                    ("restore", "vdd") => circuit::RESTORE,
                    _ => return Err("invalid device role or body rail".into()),
                };
                let d = node(&mut c, d)?;
                let g = node(&mut c, g)?;
                let s = node(&mut c, s)?;
                if d < 16 || d == s {
                    return Err("expected an internal drain distinct from source".into());
                }
                c.fet(d, g, s, model);
            }
            [_, a, b, value] if id.starts_with('c') => {
                let f: f64 = value
                    .strip_suffix('f')
                    .ok_or("expected fF")?
                    .parse()
                    .map_err(|_| "invalid capacitance")?;
                let a = node(&mut c, a)?;
                let b = node(&mut c, b)?;
                if a == b || !f.is_finite() || f <= 0. {
                    return Err("invalid capacitor".into());
                }
                c.caps.push((a, b, f * 1e-15));
            }
            [".end"] => {}
            _ => return Err("unsupported external deck statement".into()),
        }
        if c.mos.len() > 4096 || c.caps.len() > 16384 || c.names.len() > 8192 {
            return Err("external circuit exceeds discovery budget".into());
        }
    }
    if c.bits.is_empty()
        || c.mos.is_empty()
        || c.bits
            .iter()
            .flat_map(|b| b.pair)
            .any(|i| !c.mos.iter().any(|m| m.nodes[1] == i))
    {
        return Err("external deck requires driven bit pairs".into());
    }
    Ok(c)
}
