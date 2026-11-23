//! Combinational 2LAL logic as a [`crate::lal2_chain`] with its Bennett
//! copies built (issue #419: the index decoder, the comparators, the
//! opcode decode).
//!
//! A [`Net`] lists its primary inputs (level 0) and its gates, each one
//! level after its latest input. A gate input at a lower level is read
//! through a chain of copies, `x` delayed by `d` levels (`x d<d>`); a
//! reverse gate reads its inputs' copies two levels after its forward
//! inputs. Every gate's copies are buffer stages, as an array builds them
//! (two per copied signal at least: its readers' reverse gates need them);
//! the last copy's own reverse input is ideal, and so is every copy of a
//! primary input (their producer's, as the #20 slice's inputs' copies
//! are). Each output carries its fan-out of reader stages (buffer stages
//! reading it and, in their reverse gates, its copy two levels later, as
//! its readers in an array do; one stage load per reader would share one
//! unit name), and two copies for them. The readers stand for the blocks
//! that read the output and are metered apart from the net.
//!
//! The logic stages and the copy stages are metered apart, so a deck's
//! copies are measured, not priced by the #20 slice's 14:9 ratio.

use std::collections::BTreeMap;

use crate::lal2_chain::{Chain, Kind, Op, Signal, polarity};

/// One gate: name, function, inputs (`~x`: the complement of `x`).
#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    /// The name (a base: its signals are `<name>_`, `<name>d<d>_`).
    pub name: String,
    /// The function.
    pub op: Op,
    /// The inputs, primary inputs or earlier gates.
    pub ins: Vec<String>,
}

/// A net of gates.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Net {
    /// The primary inputs.
    pub inputs: Vec<String>,
    /// The gates, each after its inputs.
    pub gates: Vec<Gate>,
    /// The outputs and their fan-out (reader stages).
    pub outputs: Vec<(String, usize)>,
}

/// Signal `x` delayed by `d` levels.
pub fn name(x: &str, d: isize) -> String {
    if d == 0 {
        format!("{x}_")
    } else {
        format!("{x}d{d}_")
    }
}

/// Reader `i` of output `o`.
pub fn reader(o: &str, i: usize) -> String {
    format!("{o}r{i}_")
}

impl Net {
    /// The reader stages of every output.
    pub fn readers(&self) -> Vec<String> {
        let each = |(o, k): &(String, usize)| (0..*k).map(|i| reader(o, i)).collect::<Vec<_>>();
        self.outputs.iter().flat_map(each).collect()
    }

    /// Every input's and gate's level.
    pub fn levels(&self) -> BTreeMap<String, isize> {
        let mut lv: BTreeMap<String, isize> = self.inputs.iter().map(|x| (x.clone(), 0)).collect();
        for g in &self.gates {
            let l = g.ins.iter().map(|i| lv[polarity(i).0]).max().unwrap_or(0) + 1;
            lv.insert(g.name.clone(), l);
        }
        lv
    }

    /// The values of every input and gate for one wave of inputs.
    pub fn eval(&self, x: &[bool]) -> BTreeMap<String, bool> {
        let mut v: BTreeMap<String, bool> =
            self.inputs.iter().cloned().zip(x.iter().copied()).collect();
        for g in &self.gates {
            let ins: Vec<bool> = g
                .ins
                .iter()
                .map(|i| {
                    let (s, inv) = polarity(i);
                    v[s] != inv
                })
                .collect();
            v.insert(g.name.clone(), g.op.eval(&ins));
        }
        v
    }

    /// The deepest copy each signal needs.
    fn depth(&self) -> BTreeMap<String, isize> {
        let lv = self.levels();
        let mut d: BTreeMap<String, isize> = lv.keys().map(|k| (k.clone(), 0)).collect();
        for g in &self.gates {
            for i in &g.ins {
                let s = polarity(i).0;
                let e = d.get_mut(s).expect("a declared input");
                *e = (*e).max(lv[&g.name] + 1 - lv[s]);
            }
        }
        for (o, _) in &self.outputs {
            let e = d.get_mut(o).expect("a declared output");
            *e = (*e).max(2);
        }
        d
    }

    /// The gates' copy stages.
    pub fn copy_stages(&self) -> usize {
        let d = self.depth();
        self.gates.iter().map(|g| d[&g.name] as usize).sum()
    }

    /// The net over `waves` (inputs per wave, wave −1 first).
    pub fn chain(&self, waves: &[Vec<bool>]) -> Chain {
        let (lv, depth) = (self.levels(), self.depth());
        let vals: Vec<BTreeMap<String, bool>> = waves.iter().map(|w| self.eval(w)).collect();
        let values = |s: &str| -> Vec<Option<bool>> { vals.iter().map(|v| Some(v[s])).collect() };
        let read = |i: &str, d: isize| {
            let (s, inv) = polarity(i);
            let n = name(s, d);
            if inv { format!("~{n}") } else { n }
        };
        let mut signals = Vec::new();
        let driven = |n: String, level: isize, s: &str| Signal {
            name: n,
            level,
            kind: Kind::Driven,
            values: values(s),
        };
        for x in &self.inputs {
            for d in 0..=depth[x] {
                signals.push(driven(name(x, d), d, x));
            }
        }
        let stage =
            |n: String, level: isize, op: Op, fwd: Vec<String>, rev: Vec<String>, s: &str| Signal {
                name: n,
                level,
                kind: Kind::Stage {
                    op,
                    fwd,
                    rev,
                    gated: None,
                },
                values: values(s),
            };
        let mut copies = Vec::new();
        for g in &self.gates {
            let l = lv[&g.name];
            let at = |i: &String, off: isize| read(i, l + off - lv[polarity(i).0]);
            let fwd = g.ins.iter().map(|i| at(i, -1)).collect();
            let rev = g.ins.iter().map(|i| at(i, 1)).collect();
            signals.push(stage(name(&g.name, 0), l, g.op, fwd, rev, &g.name));
            let n = depth[&g.name];
            for d in 1..=n {
                let (f, r) = (name(&g.name, d - 1), name(&g.name, d + 1));
                copies.push(stage(
                    name(&g.name, d),
                    l + d,
                    Op::Buf,
                    vec![f],
                    vec![r],
                    &g.name,
                ));
            }
            copies.push(driven(name(&g.name, n + 1), l + n + 1, &g.name));
        }
        signals.extend(copies);
        for (o, k) in &self.outputs {
            for i in 0..*k {
                let (f, r) = (vec![name(o, 0)], vec![name(o, 2)]);
                signals.push(stage(reader(o, i), lv[o] + 1, Op::Buf, f, r, o));
            }
        }
        Chain {
            signals,
            loads: Vec::new(),
            extras: Vec::new(),
            cycles: waves.len() - 1,
            domain: String::new(),
            balanced: false,
            symtree: false,
        }
    }
}

/// The waves of one run over `inputs`: two warm-up waves (wave −1 and 0)
/// repeating the first, the inputs, and `tail` trailing waves repeating
/// the last, so that the deepest copy's pulse of the last input ends inside
/// the run.
pub fn waves(inputs: &[Vec<bool>], tail: usize) -> Vec<Vec<bool>> {
    let mut v = vec![inputs[0].clone(); 2];
    v.extend(inputs.iter().cloned());
    v.extend(std::iter::repeat_n(inputs[inputs.len() - 1].clone(), tail));
    v
}

/// The cycles of a run over `waves` that carry an input of the list (from
/// cycle 1: the warm-up wave 0 is cycle 0's).
pub fn measured(inputs: usize) -> std::ops::Range<usize> {
    1..inputs + 1
}

/// The bits of `x` (low first), `n` of them.
pub fn bits(x: u64, n: usize) -> Vec<bool> {
    (0..n).map(|i| x >> i & 1 == 1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_reach_every_reverse_input() {
        // q = (a ∧ b) ∧ c: c is read one level late
        let net = Net {
            inputs: ["a", "b", "c"].map(String::from).to_vec(),
            gates: vec![
                Gate {
                    name: "g".into(),
                    op: Op::And,
                    ins: vec!["a".into(), "~b".into()],
                },
                Gate {
                    name: "q".into(),
                    op: Op::And,
                    ins: vec!["g".into(), "c".into()],
                },
            ],
            outputs: vec![("q".into(), 3)],
        };
        let lv = net.levels();
        assert_eq!((lv["g"], lv["q"]), (1, 2));
        assert_eq!(net.copy_stages(), 4);
        let inputs: Vec<Vec<bool>> = (0..8).map(|x| bits(x, 3)).collect();
        let w = waves(&inputs, 2);
        assert_eq!(w.len(), 12);
        let c = net.chain(&w);
        c.check().unwrap();
        assert_eq!(net.readers(), ["qr0_", "qr1_", "qr2_"]);
        assert!(c.get("qr2_").is_some() && c.loads.is_empty());
        let q = c.get("q_").unwrap();
        let Kind::Stage { fwd, rev, .. } = &q.kind else {
            panic!()
        };
        assert_eq!(
            (fwd.clone(), rev.clone()),
            (
                vec!["g_".into(), "cd1_".into()],
                vec!["gd2_".into(), "cd3_".into()]
            )
        );
        // wave 2 is input 0b000 ... wave 2 + 3 is 0b011: g = a ∧ ¬b
        assert_eq!(c.get("g_").unwrap().values[2 + 1], Some(true));
        assert_eq!(c.get("g_").unwrap().values[2 + 3], Some(false));
        assert!(matches!(c.get("qd3_").unwrap().kind, Kind::Driven));
        assert_eq!(measured(8), 1..9);
    }
}
