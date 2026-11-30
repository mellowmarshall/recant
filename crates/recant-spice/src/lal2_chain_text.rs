//! A plain-text form of a [`Chain`] of ungated latch-pair stages and
//! ideal drivers (issue #1013): what one crate schedules (a kernel of
//! `recant-netlist`) and another places (the slices of `recant-layout`)
//! without either depending on the other. One item a line:
//!
//! - `cycles <n>`;
//! - `driven <name> <level> <values>`;
//! - `stage <name> <level> <op> <fwd,…> <rev,…> <values>`, `op` one of
//!   `buf`, `and`, `xor`, `mux`;
//! - `load <signal> <phase>`.
//!
//! Values are one character a wave, wave −1 first: `1`, `0`, or `-` (no
//! pulse). A chain with links, gated stages, a select, extra sources, a
//! clock domain, or balanced or shared-tree gates has no text form.

use crate::lal2_chain::{Chain, Kind, Load, Op, Signal};

fn op_name(op: Op) -> Result<&'static str, String> {
    Ok(match op {
        Op::Buf => "buf",
        Op::And => "and",
        Op::Xor => "xor",
        Op::Mux => "mux",
        Op::Select(_) => return Err("a select stage has no text form".into()),
    })
}

fn values(v: &[Option<bool>]) -> String {
    v.iter()
        .map(|x| match x {
            Some(true) => '1',
            Some(false) => '0',
            None => '-',
        })
        .collect()
}

/// The text of `c`, or why it has none (module notes).
pub fn write(c: &Chain) -> Result<String, String> {
    if !c.extras.is_empty() || !c.domain.is_empty() || c.balanced || c.symtree {
        return Err("extra sources, a domain, or balanced or shared-tree gates".into());
    }
    let mut s = format!("cycles {}\n", c.cycles);
    for x in &c.signals {
        let (name, lv, vals) = (&x.name, x.level, values(&x.values));
        s += &match &x.kind {
            Kind::Driven => format!("driven {name} {lv} {vals}\n"),
            Kind::Stage {
                op,
                fwd,
                rev,
                gated: None,
            } => format!(
                "stage {name} {lv} {} {} {} {vals}\n",
                op_name(*op)?,
                fwd.join(","),
                rev.join(",")
            ),
            _ => return Err(format!("{name}: a link or a gated stage")),
        };
    }
    for l in &c.loads {
        s += &format!("load {} {}\n", l.from, l.ph);
    }
    Ok(s)
}

fn parse_values(v: &str) -> Result<Vec<Option<bool>>, String> {
    v.chars()
        .map(|c| match c {
            '1' => Ok(Some(true)),
            '0' => Ok(Some(false)),
            '-' => Ok(None),
            _ => Err(format!("value {c:?}")),
        })
        .collect()
}

fn parse_op(s: &str) -> Result<Op, String> {
    Ok(match s {
        "buf" => Op::Buf,
        "and" => Op::And,
        "xor" => Op::Xor,
        "mux" => Op::Mux,
        _ => return Err(format!("op {s:?}")),
    })
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("number {s:?}"))
}

/// The chain of `text` (module notes).
pub fn parse(text: &str) -> Result<Chain, String> {
    let mut c = Chain::default();
    for (i, line) in text.lines().enumerate() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let item = |name: &str, lv: &str, kind: Kind, v: &str| -> Result<Signal, String> {
            Ok(Signal {
                name: name.to_string(),
                level: num(lv)?,
                kind,
                values: parse_values(v)?,
            })
        };
        let ins = |x: &str| x.split(',').map(String::from).collect::<Vec<_>>();
        let r = match w.as_slice() {
            ["cycles", n] => num(n).map(|n| c.cycles = n),
            ["driven", name, lv, v] => item(name, lv, Kind::Driven, v).map(|s| c.signals.push(s)),
            ["stage", name, lv, op, fwd, rev, v] => parse_op(op).and_then(|op| {
                let kind = Kind::Stage {
                    op,
                    fwd: ins(fwd),
                    rev: ins(rev),
                    gated: None,
                };
                item(name, lv, kind, v).map(|s| c.signals.push(s))
            }),
            ["load", from, ph] => num(ph).map(|ph| {
                c.loads.push(Load {
                    from: from.to_string(),
                    ph,
                })
            }),
            [] => Ok(()),
            _ => Err("not an item".into()),
        };
        r.map_err(|e| format!("line {}: {e}: {line:?}", i + 1))?;
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain of every op, a complement, a load and an empty wave reads
    /// back as itself; a gated stage, a select and a bad line are refused.
    #[test]
    fn text_round_trips() {
        let st = |name: &str, lv, op, fwd: &[&str], rev: &[&str]| Signal {
            name: name.into(),
            level: lv,
            kind: Kind::Stage {
                op,
                fwd: fwd.iter().map(|x| x.to_string()).collect(),
                rev: rev.iter().map(|x| x.to_string()).collect(),
                gated: None,
            },
            values: vec![Some(true), None, Some(false)],
        };
        let dr = |name: &str, lv| Signal {
            name: name.into(),
            level: lv,
            kind: Kind::Driven,
            values: vec![Some(false), Some(true), Some(true)],
        };
        let c = Chain {
            signals: vec![
                dr("a_", 0),
                dr("b_", 0),
                st("g_", 1, Op::And, &["a_", "~b_"], &["a2_", "~b2_"]),
                st("h_", 2, Op::Xor, &["g_", "a1_"], &["g3_", "a3_"]),
                st(
                    "m_",
                    3,
                    Op::Mux,
                    &["h_", "x_", "y_"],
                    &["h4_", "x4_", "y4_"],
                ),
                st("q_", 4, Op::Buf, &["m_"], &["m5_"]),
            ],
            loads: vec![Load {
                from: "q_".into(),
                ph: 5,
            }],
            cycles: 2,
            ..Chain::default()
        };
        let text = write(&c).expect("text");
        assert!(
            text.contains("stage g_ 1 and a_,~b_ a2_,~b2_ 1-0\n"),
            "{text}"
        );
        assert_eq!(parse(&text), Ok(c.clone()));
        let mut gated = c.clone();
        if let Kind::Stage { gated: g, .. } = &mut gated.signals[5].kind {
            *g = Some(["x".into(), "y".into()]);
        }
        assert!(write(&gated).unwrap_err().contains("q_"));
        let mut sel = c;
        if let Kind::Stage { op, .. } = &mut sel.signals[5].kind {
            *op = Op::Select(2);
        }
        assert!(write(&sel).unwrap_err().contains("select"));
        let e = parse("cycles 2\nstage g_ 1 nand a_ b_ 1\n").unwrap_err();
        assert!(e.contains("line 2") && e.contains("nand"), "{e}");
    }
}
