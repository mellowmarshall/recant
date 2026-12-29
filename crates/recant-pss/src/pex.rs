use crate::{
    Result,
    circuit::{Bit, Circuit},
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn pinned(path: &Path, pin: &str) -> Result<String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut p = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    p.stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())?;
    let check = p.wait_with_output().map_err(|e| e.to_string())?;
    if !check.status.success() || !check.stdout.starts_with(pin.as_bytes()) {
        return Err("unexpected extracted reference deck".into());
    }
    Ok(text.to_ascii_lowercase())
}

pub fn extracted(kind: &str, path: &Path, low: f64) -> Result<Circuit> {
    let (pin, mut c, seed) = match kind {
        "xor" => (
            "9737f93faa31f89fa71e6419f94988bafe5cac0a4ec0b72f4806446264466482",
            Circuit::new(1.8, 250e3, low, 3),
            "",
        ),
        "row" => (
            "8900142b1ac08b2d5289a0df6d694e0970483401c6f9bfddaa658de4ee1b43cc",
            Circuit::new(1.9, 1e6, low, 12),
            "",
        ),
        "mac-a" | "mac-b" => (
            "ddd7178c9cb3ba81b763995536db1737b43947a6f5deec2dba2a55aa53a859e0",
            Circuit::new(1.8, 1e6, low, if kind == "mac-a" { 12 } else { 24 }),
            if kind == "mac-a" { "a_" } else { "b_" },
        ),
        _ => return Err("unknown extracted cell".into()),
    };
    c.row = kind == "row";
    let mut resistors = 0;
    let deck = pinned(path, pin)?;
    for line in deck.lines().skip(1) {
        if line == ".control" {
            break;
        }
        let t: Vec<_> = line.split_whitespace().collect();
        if t.is_empty() {
            continue;
        }
        let name = t[0];
        if !seed.is_empty() && !name.contains(&format!("_{seed}")) {
            continue;
        }
        let net = |s: &str| {
            s.trim_start_matches(seed)
                .trim_end_matches("_int")
                .to_string()
        };
        match name.as_bytes()[0] {
            b'r' => {
                let k = resistors;
                if k >= 4 || net(t[2]) != format!("s{k}") {
                    return Err("bad clock tree".into());
                }
                c.r[k] = t[3].parse().map_err(|_| "bad resistance")?;
                resistors += 1;
            }
            b'm' => {
                if t.len() != 13
                    || t[12] != "m=1"
                    || !matches!(t[4], "0" | "suba" | "subb" | "vdd" | "vddb")
                {
                    return Err(format!("unsupported MOS {line}"));
                }
                let [d, g, s] = [1, 2, 3].map(|i| c.node(net(t[i])));
                c.fet(d, g, s, &t[5..12].join(" "));
            }
            b'c' => {
                let [a, b] = [1, 2].map(|i| c.node(net(t[i])));
                let value = t[3]
                    .strip_suffix('f')
                    .ok_or("expected fF")?
                    .parse::<f64>()
                    .map_err(|_| "bad capacitance")?;
                c.caps.push((a, b, value * 1e-15));
            }
            _ => {}
        }
    }
    let (mos, caps) = match kind {
        "xor" => (112, 237),
        "row" => (2304, 5697),
        _ => (1332, 3969),
    };
    if c.mos.len() != mos || c.caps.len() != caps || resistors != 4 {
        return Err(format!(
            "incomplete {kind}: {} MOS, {} caps, {resistors} clock resistors",
            c.mos.len(),
            c.caps.len()
        ));
    }
    if kind == "xor" {
        xor_bits(&mut c);
    } else {
        row_bits(&mut c, seed == "b_");
    }
    Ok(c)
}

pub fn xor_bits(c: &mut Circuit) {
    let mut word = [1, 0];
    for _ in 0..3 {
        for j in 0..4 {
            for (b, &bit) in word.iter().enumerate() {
                if c.bits.len() < 8 {
                    let pair = [0, 1].map(|z| c.ids[&format!("x{j}b{b}c0z{z}h")]);
                    c.bits.push(Bit {
                        pair,
                        phase: j,
                        values: Vec::new(),
                    });
                }
                c.bits[2 * j + b].values.push(bit);
            }
            word[1 - j % 2] ^= word[j % 2];
        }
    }
}

fn row_bits(c: &mut Circuit, b: bool) {
    let x = if b { [0, 3, 1] } else { [3, 1, 2] };
    let mut a = [0; 3];
    for cycle in 0..c.orbit {
        for j in 0..18 {
            let pe = j / 6;
            let bit = ((x[pe] * 16 + a[pe]) >> (5 - j % 6)) & 1;
            if cycle == 0 {
                let pair = [0, 1].map(|z| c.ids[&format!("x0b{j:02}c0z{z}h")]);
                c.bits.push(Bit {
                    pair,
                    phase: 0,
                    values: Vec::new(),
                });
            }
            c.bits[j].values.push(bit);
        }
        a.rotate_right(1);
        for (k, sum) in a.iter_mut().enumerate() {
            let idx = if c.row { (k + 2) % 3 } else { k };
            *sum = (*sum + if idx == 1 { 16 - x[idx] } else { x[idx] }) % 16;
        }
    }
}
