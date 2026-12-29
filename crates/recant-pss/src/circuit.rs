use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, TAU};

#[derive(Clone)]
pub struct Fet {
    pub nodes: [usize; 3],
    pub body: usize,
    pub model: usize,
    pub weak: bool,
}

#[derive(Clone)]
pub struct Bit {
    pub pair: [usize; 2],
    pub phase: usize,
    pub values: Vec<usize>,
}

#[derive(Clone)]
pub struct Circuit {
    pub names: Vec<String>,
    pub ids: HashMap<String, usize>,
    pub models: Vec<String>,
    pub mos: Vec<Fet>,
    pub caps: Vec<(usize, usize, f64)>,
    pub initial: Vec<f64>,
    pub r: [f64; 4],
    pub vdd: f64,
    pub hz: f64,
    pub low: f64,
    pub third: f64,
    pub shifted: bool,
    pub orbit: usize,
    pub copies: usize,
    pub tank: Option<Tank>,
    pub bits: Vec<Bit>,
    pub memory: Vec<usize>,
    pub tile_count: usize,
    pub row: bool,
}

impl Circuit {
    pub fn new(vdd: f64, hz: f64, low: f64, orbit: usize) -> Self {
        let mut cell = Self {
            names: Vec::new(),
            ids: HashMap::new(),
            mos: Vec::new(),
            models: Vec::new(),
            caps: Vec::new(),
            initial: Vec::new(),
            r: [2.6; 4],
            vdd,
            hz,
            low,
            third: 0.,
            shifted: false,
            orbit,
            copies: 1,
            tank: None,
            bits: Vec::new(),
            memory: Vec::new(),
            tile_count: 0,
            row: false,
        };
        for name in [
            "0", "vdd", "ld", "ldb", "p0", "p1", "p2", "p3", "y0", "y1", "y2", "y3", "s0", "s1",
            "s2", "s3",
        ] {
            cell.node(name.into());
        }
        cell.initial[1] = vdd;
        cell.initial[3] = vdd;
        for k in 0..4 {
            cell.initial[4 + k] = cell.clock(k, 0.);
            cell.initial[12 + k] = cell.initial[4 + k];
        }
        cell
    }

    pub fn clock(&self, k: usize, t: f64) -> f64 {
        let angle = TAU * t - k as f64 * FRAC_PI_2;
        let (dc, a1, a3) = self.amplitudes();
        dc + a1 * angle.sin() + a3 * (3. * angle).sin()
    }

    pub fn node(&mut self, name: String) -> usize {
        if let Some(&i) = self.ids.get(&name) {
            return i;
        }
        let i = self.names.len();
        self.ids.insert(name.clone(), i);
        self.names.push(name);
        self.initial.push(0.);
        i
    }

    pub fn fet(&mut self, d: usize, g: usize, s: usize, model: &str) {
        let body = usize::from(model.starts_with('p'));
        let weak = model.contains(" l=1u ") && s == 0;
        let index = self
            .models
            .iter()
            .position(|m| m == model)
            .unwrap_or_else(|| {
                self.models.push(model.to_owned());
                self.models.len() - 1
            });
        if g == 2 {
            self.initial[d] = self.initial[s];
        }
        self.mos.push(Fet {
            nodes: [g, d, s],
            body,
            model: index,
            weak,
        });
    }

    pub fn sort_models(&mut self) {
        let mut sorted = self.models.clone();
        sorted.sort();
        for m in &mut self.mos {
            m.model = sorted.binary_search(&self.models[m.model]).unwrap();
        }
        self.models = sorted;
    }

    pub fn add_tank(&mut self) {
        for k in 0..4 {
            self.initial[8 + k] = -0.5 * self.vdd * (k as f64 * FRAC_PI_2).cos();
        }
        let pad = 4e-12;
        let load = if self.row {
            let phases = [2589., 2219., 2261., 1918.];
            for (k, c) in phases.iter().enumerate().skip(1) {
                self.caps.push((12 + k, 0, (phases[0] - c) * 1e-15));
            }
            phases[0] * 1e-15
        } else {
            self.tile_count as f64 * 71e-15
        };
        let memory = if self.memory.is_empty() { 0. } else { 96e-15 };
        let nominal = pad + self.copies as f64 * (load + memory);
        let w = TAU * self.hz;
        self.tank = Some(Tank {
            c: pad,
            l: 1. / (w * w * nominal),
            z: 1. / (w * nominal),
            loss: 1. / 80.,
            gain: 0.25,
            lock: 0.10,
            amp: self.vdd / 2.,
        });
    }
}

#[derive(Clone)]
pub struct Tank {
    pub c: f64,
    pub l: f64,
    pub z: f64,
    pub loss: f64,
    pub gain: f64,
    pub lock: f64,
    pub amp: f64,
}

pub const DRIVE: &str = "nmos_3p3 w=0.5u l=0.28u ad=0.24p as=0.24p pd=1.96u ps=1.96u";
pub const WEAK: &str = "nmos_3p3 w=0.28u l=1u ad=0.1344p as=0.1344p pd=1.52u ps=1.52u";
pub const KEEP: &str = "nmos_3p3 w=0.28u l=0.28u ad=0.1344p as=0.1344p pd=1.52u ps=1.52u";
pub const RESTORE: &str = "pmos_3p3 w=1u l=0.28u ad=0.48p as=0.48p pd=2.96u ps=2.96u";

pub fn array(n: usize, columns: usize) -> Circuit {
    let mut c = Circuit::new(1.9, 1e6, 0., 1);
    for i in 0..n {
        let d = c.node(format!("x{i}"));
        let s = 12 + ((i * 37) ^ (i >> 3)) % 4;
        c.fet(d, 1, s, DRIVE);
        c.initial[d] = c.initial[s];
        c.caps.push((
            d,
            0,
            (20. + 70. * ((i * 7919) % 10007) as f64 / 10007.) * 1e-15,
        ));
        if i % columns != 0 {
            c.caps.push((d - 1, d, 0.1e-15));
        }
        if i >= columns {
            c.caps.push((d - columns, d, 0.1e-15));
        }
    }
    c
}

pub fn fredkin(seeds: &[usize], asap: bool) -> Circuit {
    let mut c = if asap {
        Circuit::new(0.7, 1e9, 0., 1)
    } else {
        Circuit::new(1.9, 1e6, 0., 1)
    };
    let (drive, keep, restore) = if asap {
        (
            "nmos_lvt l=2e-8 nfin=2",
            "nmos_lvt l=2e-8 nfin=2",
            "pmos_lvt l=2e-8 nfin=2",
        )
    } else {
        (DRIVE, KEEP, RESTORE)
    };
    c.tile_count = seeds.len();
    for &seed in seeds {
        let exchange = |mut bits: [usize; 3], ctrl: usize| {
            if bits[ctrl] != 0 {
                bits.swap(1 - ctrl, 2);
            }
            bits
        };
        let bits = [seed >> 2, (seed >> 1) & 1, seed & 1];
        let mid = exchange(bits, 1);
        let prev = exchange(mid, 0);
        if bits != prev {
            c.orbit = 3;
        }
        let words = [bits, prev, mid, mid];
        let name = |j, b, h, z| format!("w{seed}_x{j}b{b}c{h}z{z}h");
        let begin = c.names.len();
        let mut feeds = HashMap::new();
        let mut edges = Vec::new();
        for (j, ctrl) in [(1, 0), (3, 1)] {
            for bit in 0..3 {
                let branches: &[usize] = if bit == ctrl { &[0] } else { &[1, 2] };
                for &h in branches {
                    for z in 0..2 {
                        let a = c.node(name(j, bit, h, z));
                        let s = if h == 0 {
                            12 + j
                        } else {
                            c.node(name(j, ctrl, 0, h - 1))
                        };
                        let active = (h == 0 || words[j][ctrl] == h - 1) && words[j][bit] == z;
                        feeds.insert(a, (s, if active { 12 + j } else { 0 }));
                        let other = if h == 2 { 3 - ctrl - bit } else { bit };
                        for (k, b) in [(j - 1, bit), ((j + 1) % 4, other)] {
                            let dst = c.node(name(k, b, 0, z));
                            feeds.insert(dst, (12 + k, if words[k][b] == z { 12 + k } else { 0 }));
                            edges.push((a, dst));
                            edges.push((dst, a));
                        }
                    }
                }
            }
        }
        let opposite: Vec<_> = c.names[begin..]
            .iter()
            .map(|name| {
                let other = if name.ends_with("0h") { "1h" } else { "0h" };
                c.ids[&format!("{}{other}", &name[..name.len() - 2])]
            })
            .collect();
        let opposite = |i: usize| opposite[i - begin];
        for (d, g) in edges {
            c.fet(d, g, feeds[&d].0, drive);
            c.fet(d, opposite(g), 0, keep);
        }
        for d in begin..c.names.len() {
            let (s, launch) = feeds[&d];
            c.fet(d, opposite(d), 0, keep);
            c.fet(d, opposite(d), s, restore);
            c.fet(d, 2, launch, drive);
            c.fet(d, 3, launch, restore);
            c.caps.push((d, 0, if asap { 0.5e-15 } else { 5e-15 }));
        }
        for (b, &bit) in bits.iter().enumerate() {
            c.bits.push(Bit {
                pair: [0, 1].map(|z| c.ids[&name(0, b, 0, z)]),
                phase: 0,
                values: vec![bit, exchange(exchange(bits, 0), 1)[b], prev[b]],
            });
        }
    }
    c
}

pub fn read_ports(c: &mut Circuit) {
    for phase in 0..4 {
        let [word, bus, sample, recover] = [0, 1, 2, 3].map(|k| 12 + (phase + k) % 4);
        let nodes = [
            "q", "qb", "m", "mb", "bit", "bitb", "sense", "senseb", "out", "outb",
        ]
        .map(|name| c.node(format!("xm{phase}_{name}")));
        let [q, qb, m, mb, bl, blb, sa, sab, out, outb] = nodes;
        for (node, source) in nodes
            .into_iter()
            .zip([1, 0, bus, 0, bus, 0, sample, 0, recover, 0])
        {
            c.initial[node] = c.initial[source];
            c.memory.push(node);
        }
        let fet = |c: &mut Circuit, d, g, s, kind: char, w: f64| {
            let area = w * 0.5;
            let edge = (2000. * (w + 0.5)).round() / 1000.;
            c.fet(
                d,
                g,
                s,
                &format!(
                    "{kind}mos_3p3 w={w}u l=0.28u ad={area}p as={area}p pd={edge}u ps={edge}u"
                ),
            );
        };
        for (a, b, m, line, other, sense) in [(q, qb, m, bl, blb, sa), (qb, q, mb, blb, bl, sab)] {
            fet(c, a, b, 1, 'p', 0.22);
            fet(c, a, b, 0, 'n', 0.44);
            fet(c, m, a, bus, 'n', 0.44);
            fet(c, line, word, m, 'n', 0.44);
            fet(c, line, other, bus, 'p', 4.);
            fet(c, line, other, 0, 'n', 1.5);
            fet(c, line, sense, bus, 'n', 2.5);
            c.caps.push((line, 0, 35e-15));
        }
        for (a, b, clk, pos, neg, rev) in [
            (sa, sab, sample, bl, blb, Some([out, outb])),
            (out, outb, recover, sa, sab, None),
        ] {
            for (j, (d, other, g)) in [(a, b, pos), (b, a, neg)].into_iter().enumerate() {
                fet(c, d, g, clk, 'n', 0.33);
                fet(c, d, other, clk, 'p', 0.66);
                fet(c, d, other, 0, 'n', 0.33);
                if let Some(r) = rev {
                    fet(c, d, r[j], clk, 'n', 0.33);
                }
                c.caps.push((d, 0, 5e-15));
            }
        }
        for (offset, pair) in [[qb, q], [blb, bl], [sab, sa], [outb, out]]
            .into_iter()
            .enumerate()
        {
            c.bits.push(Bit {
                pair,
                phase: (phase + offset) % 4,
                values: vec![1; c.orbit],
            });
        }
    }
}

pub fn xor(low: f64, clamped: bool) -> Circuit {
    let mut c = Circuit::new(1.8, 250e3, low, 3);
    let mut logic = [[[0; 2]; 2]; 4];
    for (j, stage) in logic.iter_mut().enumerate() {
        for (b, pair) in stage.iter_mut().enumerate() {
            *pair = [0, 1].map(|z| c.node(format!("x{j}b{b}c0z{z}h")));
        }
    }
    crate::pex::xor_bits(&mut c);
    for (j, stage) in logic.iter().enumerate() {
        let clk = 12 + j;
        for b in 0..2 {
            let seed = c.bits[2 * j + b].values[if j == 0 { 0 } else { 2 }];
            for z in 0..2 {
                let d = stage[b][z];
                let opposite = stage[b][1 - z];
                let launch = if seed == z { clk } else { 0 };
                c.fet(d, opposite, clk, RESTORE);
                c.fet(d, opposite, 0, KEEP);
                c.fet(d, 2, launch, DRIVE);
                c.fet(d, 3, launch, RESTORE);
                c.caps.push((d, 0, 35e-15));
                for (neighbor, control) in [((j + 3) % 4, 1 - j % 2), ((j + 1) % 4, j % 2)] {
                    let g = logic[neighbor][b];
                    if b == control {
                        c.fet(d, g[z], clk, DRIVE);
                        if clamped {
                            c.fet(d, g[1 - z], 0, WEAK);
                        }
                    } else {
                        for value in 0..2 {
                            c.fet(d, g[z ^ value], stage[control][value], DRIVE);
                        }
                    }
                }
            }
        }
    }
    c
}
