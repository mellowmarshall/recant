use super::{Invalid, Result, Tapeout, require};
use std::str::Lines;

#[doc = "Electrical values summed from parsed SPEF elements."]
#[derive(Debug, PartialEq)]
pub struct NetTotals {
    #[doc = "Resolved spatial link identifier."]
    pub name: String,
    #[doc = "Series element count."]
    pub resistors: usize,
    #[doc = "Shunt node count, including the receiver load."]
    pub capacitors: usize,
    #[doc = "Sum of all series resistances in ohms."]
    pub r_ohm: f64,
    #[doc = "Sum of all capacitances to ground in fF."]
    pub c_ff: f64,
}

fn line<'a>(lines: &mut Lines<'a>, expected: &str) -> Result<()> {
    require(
        lines.next() == Some(expected),
        &format!("expected SPEF {expected}"),
    )
}

fn value(lines: &mut Lines<'_>, prefix: &str) -> Result<f64> {
    lines
        .next()
        .and_then(|s| s.strip_prefix(prefix))
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or_else(|| Invalid(format!("invalid SPEF connection or value after {prefix}")))
}

fn parity(actual: f64, expected: f64) -> Result<()> {
    require(
        actual == expected || (actual - expected).abs() / expected < 1e-9,
        "SPEF extraction mismatch",
    )
}

impl Tapeout {
    #[doc = "Resolve the name map, walk each connected pi ladder and verify shunts, series values and totals."]
    pub fn verify_spef(&self, spef: &str) -> Result<Vec<NetTotals>> {
        let mut lines = spef.lines();
        line(&mut lines, r#"*SPEF "IEEE 1481-1998""#)?;
        line(&mut lines, &format!("*DESIGN \"{}\"", self.id))?;
        for field in ["*DATE", "*VENDOR", "*PROGRAM", "*VERSION", "*DESIGN_FLOW"] {
            let quoted = lines
                .next()
                .and_then(|s| s.strip_prefix(field))
                .and_then(|s| s.strip_prefix(" \""))
                .and_then(|s| s.strip_suffix('"'));
            require(
                quoted.is_some_and(|s| !s.is_empty() && !s.contains('"')),
                "bad SPEF header",
            )?;
        }
        for expected in [
            "*DIVIDER /",
            "*DELIMITER :",
            "*BUS_DELIMITER [ ]",
            "*T_UNIT 1 PS",
            "*C_UNIT 1 FF",
            "*R_UNIT 1 OHM",
            "*L_UNIT 1 HENRY",
            "*NAME_MAP",
        ] {
            line(&mut lines, expected)?;
        }
        let mut map = Vec::new();
        for n in &self.nets {
            let (key, name) = lines
                .next()
                .and_then(|l| l.split_once(' '))
                .ok_or_else(|| Invalid("bad name map".into()))?;
            require(
                key == format!("*{}", map.len() + 1) && name == n.name,
                "wrong SPEF mapping",
            )?;
            map.push((key, name));
        }
        let mut parsed = Vec::new();
        for ((key, name), net) in map.into_iter().zip(&self.nets) {
            let total = value(&mut lines, &format!("*D_NET {key} "))?;
            parity(total, net.rc.c_total_ff)?;
            line(&mut lines, "*CONN")?;
            let source = format!("{}:TX_{name}", net.source);
            let target = format!("{}:RX_{name}", net.target);
            line(&mut lines, &format!("*I {source} O"))?;
            line(&mut lines, &format!("*I {target} I"))?;
            let segments = &net.rc.pi_segments;
            let end = segments.len();
            let node = |i: usize| match i {
                0 => source.clone(),
                _ if i == end => target.clone(),
                _ => format!("{key}:{i}"),
            };
            line(&mut lines, "*CAP")?;
            let mut c_ff = 0.;
            let mut prev = 0.;
            for i in 0..=end {
                let next = segments.get(i).map_or(net.rc.load_cap_ff, |s| s.half_c_ff);
                let c = value(&mut lines, &format!("{} {} ", i + 1, node(i)))?;
                parity(c, prev + next)?;
                c_ff += c;
                prev = next;
            }
            line(&mut lines, "*RES")?;
            let mut r_ohm = 0.;
            for (i, s) in segments.iter().enumerate() {
                let r = value(
                    &mut lines,
                    &format!("{} {} {} ", i + 1, node(i), node(i + 1)),
                )?;
                parity(r, s.r_ohm)?;
                r_ohm += r;
            }
            line(&mut lines, "*END")?;
            parity(r_ohm, net.rc.r_total_ohm)?;
            parity(c_ff, net.rc.c_total_ff)?;
            parity(c_ff, total)?;
            parsed.push(NetTotals {
                name: name.into(),
                r_ohm,
                c_ff,
                resistors: end,
                capacitors: end + 1,
            });
        }
        require(
            lines.next().is_none(),
            "unexpected SPEF net or trailing data",
        )?;
        Ok(parsed)
    }
}
