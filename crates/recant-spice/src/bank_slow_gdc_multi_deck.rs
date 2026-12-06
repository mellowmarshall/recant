use crate::bank::{Cx, Design, ORDER};
use crate::bank_cosim::{self as bc, theta};
use crate::bank_slow::STROBES;
use crate::bank_slow_run::{Cycle, strobe_time};
use crate::clocks::Timing;
use crate::energy;
use crate::lal2_chain::{Chain, Kind, Load, Op, Signal};

#[doc = "Even rails in matrix row and column order."]
pub const PHASES: [usize; 4] = [0, 2, 4, 6];

pub(crate) fn chain(cycles: usize) -> Result<Chain, String> {
    let a: Vec<_> = (0..cycles + 2).map(|w| Some(w & 1 != 0)).collect();
    let b: Vec<_> = (0..cycles + 2).map(|w| Some(w & 2 != 0)).collect();
    let q: Vec<_> = a.iter().zip(&b).map(|(a, b)| Some(a != b)).collect();
    let mut out = Chain {
        cycles,
        symtree: true,
        ..Chain::default()
    };
    for (ph, level) in PHASES.into_iter().zip([0, 2, 4, -2]) {
        let names = [
            format!("a{ph}"),
            format!("b{ph}"),
            format!("ar{ph}"),
            format!("br{ph}"),
        ];
        for (n, (l, v)) in names.iter().zip([
            (level - 1, &a),
            (level - 1, &b),
            (level + 1, &a),
            (level + 1, &b),
        ]) {
            out.signals.push(Signal {
                name: n.clone(),
                level: l,
                kind: Kind::Driven,
                values: v.clone(),
            });
        }
        out.signals.push(Signal {
            name: format!("s{ph}"),
            level,
            kind: Kind::Stage {
                op: Op::Xor,
                fwd: names[..2].to_vec(),
                rev: names[2..].to_vec(),
                gated: None,
            },
            values: q.clone(),
        });
        out.loads.push(Load {
            from: format!("s{ph}"),
            ph: ph + 1,
        });
    }
    out.check()?;
    Ok(out)
}

pub(crate) fn ideal_source(d: &Design, t: &Timing, ph: usize) -> String {
    let mut expr = format!("{:e}", 0.5 * d.pick.vdd);
    for k in d.bank.harmonics() {
        let v = d.target(k);
        let angle = -d.w(k) * t.peak(ph) + v.arg();
        expr.push_str(&format!(
            "+({:e})*cos({:e}*time+({angle:e}))",
            v.abs(),
            d.w(k)
        ));
    }
    format!("Bph{ph}_src ph{ph}_src 0 V = {expr}\nVph{ph} ph{ph} ph{ph}_src 0\n")
}

pub(crate) fn shift_ic(text: &str, offsets: [f64; 4]) -> String {
    text.lines()
        .map(|line| {
            if let Some(rest) = line.strip_prefix(".ic ") {
                let tokens: Vec<_> = rest
                    .split_whitespace()
                    .map(|tok| {
                        for (ph, dv) in PHASES.into_iter().zip(offsets) {
                            if let Some((lhs, rhs)) = tok.split_once('=')
                                && let Some(node) =
                                    lhs.strip_prefix("v(").and_then(|n| n.strip_suffix(')'))
                                && (node == format!("bk{ph}")
                                    || node == format!("l{ph}")
                                    || node.starts_with(&format!("b{ph}_")))
                                && let Ok(v) = rhs.parse::<f64>()
                            {
                                return format!("{lhs}={:e}", v + dv);
                            }
                        }
                        tok.to_string()
                    })
                    .collect();
                format!(".ic {}\n", tokens.join(" "))
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

pub(crate) fn extract_cycles(
    d: &Design,
    t: &Timing,
    time: &[f64],
    node: &[f64],
    ph: usize,
    first: usize,
    len: usize,
) -> Vec<Cycle> {
    (0..len)
        .map(|n| {
            let (a, b) = (n as f64 * t.cycle(), (n + 1) as f64 * t.cycle());
            let pts = bc::span(time, &[node], a, b);
            let h = bc::harmonics(&pts, t, ph, ORDER);
            let band = pts
                .iter()
                .map(|(x, _)| {
                    let th = theta(t, ph, *x);
                    let y: f64 = h
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(k, v)| (*v * Cx::polar(1.0, k as f64 * th)).re)
                        .sum();
                    (h[0].re + y - d.target_at(th)).abs()
                })
                .fold(0.0, f64::max)
                / d.pick.vdd;
            let strobed = (0..STROBES)
                .map(|j| {
                    let x = strobe_time(t, ph, first + n, j) - first as f64 * t.cycle();
                    energy::interp(time, node, x)
                })
                .collect();
            Cycle {
                v: h,
                band,
                strobed,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_phase_chain_preserves_pattern_and_bidirectional_levels() {
        let c = chain(32).unwrap();
        assert!(c.symtree);
        assert_eq!(c.cycles, 32);
        assert_eq!(c.signals.len(), 20);
        assert_eq!(c.loads.len(), 4);
        c.check().unwrap();
        for (ph, level) in PHASES.into_iter().zip([0, 2, 4, -2]) {
            let stage = c
                .signals
                .iter()
                .find(|s| s.name == format!("s{ph}"))
                .unwrap();
            assert_eq!(stage.level, level);
            assert_eq!(
                &stage.values[..4],
                &[Some(false), Some(true), Some(true), Some(false)]
            );
            let Kind::Stage {
                op,
                fwd,
                rev,
                gated,
            } = &stage.kind
            else {
                panic!("stage expected")
            };
            assert!(matches!(op, Op::Xor));
            assert!(gated.is_none());
            assert_eq!(fwd, &[format!("a{ph}"), format!("b{ph}")]);
            assert_eq!(rev, &[format!("ar{ph}"), format!("br{ph}")]);
        }
    }

    #[test]
    fn shift_ic_changes_only_matching_dc_storage_nodes() {
        let input = "R1 bk0 0 1\n.ic v(bk0)=0.35 v(b0_1)=0.25 v(l0)=0.3 v(x0_1)=0.4 v(bk2)=0.36 v(b2_1)=0.1 v(bk4)=0.2 v(bk6)=0.4 v(bk00)=0.5\n";
        let shifted = shift_ic(input, [0.001, -0.001, 0.002, -0.002]);
        assert!(shifted.starts_with("R1 bk0 0 1\n"));
        let values: Vec<_> = shifted
            .lines()
            .nth(1)
            .unwrap()
            .strip_prefix(".ic ")
            .unwrap()
            .split_whitespace()
            .map(|s| {
                let (node, v) = s.split_once('=').unwrap();
                (node, v.parse::<f64>().unwrap())
            })
            .collect();
        for ((_, got), want) in values
            .iter()
            .zip([0.351, 0.251, 0.301, 0.4, 0.359, 0.099, 0.202, 0.398, 0.5])
        {
            assert!((got - want).abs() < 1e-15);
        }
        let unchanged = shift_ic(input, [0.0; 4]);
        for (a, b) in input
            .split_whitespace()
            .filter_map(|s| s.split_once('='))
            .zip(
                unchanged
                    .split_whitespace()
                    .filter_map(|s| s.split_once('=')),
            )
        {
            assert_eq!(a.0, b.0);
            assert_eq!(a.1.parse::<f64>().unwrap(), b.1.parse::<f64>().unwrap());
        }
    }
}
