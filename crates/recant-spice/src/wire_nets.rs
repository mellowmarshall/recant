//! The routed-net statistics of Baseline A (issue #17): the summary file
//! `recant-baseline --wires` writes from the routed, OpenRCX-extracted
//! PicoRV32 (DEF routes for the lengths, SPEF for each net's wire C and R),
//! committed as `tests/data/wire_nets.tsv` and read by the 2LAL wire-load
//! mapping ([`crate::lal2_wire`]) and the preset generator
//! ([`crate::tgate_tau`]).
//!
//! One row per net set ([`DATA`] or [`CLOCK`]) and fan-out bucket
//! ([`BUCKETS`], plus [`ALL`]): the nets and load pins, the median and
//! 90th percentile (nearest rank) of the per-net routed length, SPEF wire
//! capacitance and SPEF resistance (the sum of the net's resistors), the
//! totals, the totals the platform's `setRC.tcl` predicts from the
//! per-layer lengths and via counts ([`crate::wire::Rc`]; M1's C is its
//! placeholder), the via count, and the coupling part of the wire C.

use std::fmt::Write as _;

/// The data (signal, non-clock) nets.
pub const DATA: &str = "data";

/// The clock-network nets.
pub const CLOCK: &str = "clock";

/// The fan-out bucket of every net of a set.
pub const ALL: &str = "all";

/// Fan-out buckets: `(name, lowest, highest)` load pins.
pub const BUCKETS: [(&str, usize, usize); 6] = [
    ("1", 1, 1),
    ("2", 2, 2),
    ("3", 3, 3),
    ("4", 4, 4),
    ("5-8", 5, 8),
    ("9+", 9, usize::MAX),
];

/// The column names, in order.
pub const COLUMNS: [&str; 17] = [
    "set",
    "fanout",
    "nets",
    "loads",
    "len_med_um",
    "len_p90_um",
    "c_med_f",
    "c_p90_f",
    "r_med_ohm",
    "r_p90_ohm",
    "len_total_um",
    "c_total_f",
    "r_total_ohm",
    "c_setrc_f",
    "r_setrc_ohm",
    "vias",
    "c_coupling_f",
];

/// One routed net.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Net {
    /// Load pins.
    pub loads: usize,
    /// Routed length, µm.
    pub len_um: f64,
    /// SPEF wire capacitance, farads.
    pub c: f64,
    /// SPEF resistance (sum of the net's resistors), ohms.
    pub r: f64,
    /// `setRC.tcl` capacitance from the per-layer lengths, farads.
    pub c_setrc: f64,
    /// `setRC.tcl` resistance from the per-layer lengths and vias, ohms.
    pub r_setrc: f64,
    /// Vias.
    pub vias: usize,
    /// The coupling part of `c` (SPEF capacitors between two nets), farads.
    pub c_coupling: f64,
}

/// One summary row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// [`DATA`] or [`CLOCK`].
    pub set: String,
    /// A [`BUCKETS`] name or [`ALL`].
    pub fanout: String,
    /// The numbers, in [`COLUMNS`] order after the two names.
    pub values: Vec<f64>,
}

impl Row {
    /// The column `name`.
    pub fn num(&self, name: &str) -> Result<f64, String> {
        let i = COLUMNS
            .iter()
            .position(|c| *c == name)
            .filter(|&i| i >= 2)
            .ok_or(format!("no numeric column {name}"))?;
        Ok(self.values[i - 2])
    }

    /// SPEF wire capacitance per routed µm over the set, F/µm.
    pub fn c_per_um(&self) -> Result<f64, String> {
        Ok(self.num("c_total_f")? / self.num("len_total_um")?)
    }

    /// SPEF resistance per routed µm over the set, Ω/µm.
    pub fn r_per_um(&self) -> Result<f64, String> {
        Ok(self.num("r_total_ohm")? / self.num("len_total_um")?)
    }
}

/// The nearest-rank `p` quantile (0 < p ≤ 1) of `v` (sorted here).
pub fn quantile(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    let k = ((p * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[k - 1]
}

/// The summary row of `nets` in set `set`, bucket `fanout`.
pub fn row(set: &str, fanout: &str, nets: &[Net]) -> Row {
    let col = |f: &dyn Fn(&Net) -> f64| -> Vec<f64> { nets.iter().map(f).collect() };
    let q = |f: &dyn Fn(&Net) -> f64, p: f64| quantile(&mut col(f), p);
    let sum = |f: &dyn Fn(&Net) -> f64| col(f).iter().sum::<f64>();
    let values = vec![
        nets.len() as f64,
        sum(&|n| n.loads as f64),
        q(&|n| n.len_um, 0.5),
        q(&|n| n.len_um, 0.9),
        q(&|n| n.c, 0.5),
        q(&|n| n.c, 0.9),
        q(&|n| n.r, 0.5),
        q(&|n| n.r, 0.9),
        sum(&|n| n.len_um),
        sum(&|n| n.c),
        sum(&|n| n.r),
        sum(&|n| n.c_setrc),
        sum(&|n| n.r_setrc),
        sum(&|n| n.vias as f64),
        sum(&|n| n.c_coupling),
    ];
    Row {
        set: set.into(),
        fanout: fanout.into(),
        values,
    }
}

/// The rows of one net set: every non-empty bucket, then [`ALL`].
pub fn rows(set: &str, nets: &[Net]) -> Vec<Row> {
    let mut out: Vec<Row> = BUCKETS
        .iter()
        .filter_map(|&(name, lo, hi)| {
            let b: Vec<Net> = nets
                .iter()
                .filter(|n| (lo..=hi).contains(&n.loads))
                .copied()
                .collect();
            (!b.is_empty()).then(|| row(set, name, &b))
        })
        .collect();
    out.push(row(set, ALL, nets));
    out
}

/// The summary file text: a head of `#` lines, the column names, the rows.
pub fn tsv(head: &str, rows: &[Row]) -> String {
    let mut s = String::new();
    for l in head.lines() {
        let _ = writeln!(s, "# {l}");
    }
    let _ = writeln!(s, "{}", COLUMNS.join("\t"));
    for r in rows {
        let v: Vec<String> = r.values.iter().map(|x| format!("{x:.6e}")).collect();
        let _ = writeln!(s, "{}\t{}\t{}", r.set, r.fanout, v.join("\t"));
    }
    s
}

/// Read a summary file (see [`tsv`]).
pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let head: Vec<&str> = lines
        .next()
        .ok_or("empty net summary")?
        .split('\t')
        .collect();
    if head != COLUMNS {
        return Err(format!(
            "net summary columns {head:?}, expected {COLUMNS:?}"
        ));
    }
    lines
        .enumerate()
        .map(|(i, l)| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() != COLUMNS.len() {
                return Err(format!("net summary row {}: {} fields", i + 1, f.len()));
            }
            let values = f[2..]
                .iter()
                .map(|x| x.parse().map_err(|e| format!("row {}: {x:?}: {e}", i + 1)))
                .collect::<Result<Vec<f64>, String>>()?;
            Ok(Row {
                set: f[0].into(),
                fanout: f[1].into(),
                values,
            })
        })
        .collect()
}

/// The row of `set`, `fanout`.
pub fn find<'a>(rows: &'a [Row], set: &str, fanout: &str) -> Result<&'a Row, String> {
    rows.iter()
        .find(|r| r.set == set && r.fanout == fanout)
        .ok_or(format!("no {set} {fanout} row in the net summary"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(loads: usize, len_um: f64) -> Net {
        Net {
            loads,
            len_um,
            c: len_um * 0.2e-15,
            r: len_um * 40.0,
            c_setrc: len_um * 0.17e-15,
            r_setrc: len_um * 30.0,
            vias: 4,
            c_coupling: len_um * 0.1e-15,
        }
    }

    #[test]
    fn quantiles_buckets_and_round_trip() {
        assert_eq!(quantile(&mut [3.0, 1.0, 2.0, 4.0], 0.5), 2.0);
        assert_eq!(quantile(&mut [3.0, 1.0, 2.0, 4.0], 0.9), 4.0);
        assert_eq!(
            quantile(&mut (1..=10).map(f64::from).collect::<Vec<_>>(), 0.9),
            9.0
        );
        assert!(quantile(&mut [], 0.5).is_nan());
        let nets: Vec<Net> = (1..=10).map(|k| net(1 + k % 2, k as f64)).collect();
        let r = rows(DATA, &nets);
        let names: Vec<&str> = r.iter().map(|r| r.fanout.as_str()).collect();
        assert_eq!(names, ["1", "2", ALL]);
        let one = find(&r, DATA, "1").expect("bucket 1");
        // fan-out 1: lengths 2, 4, 6, 8, 10
        assert_eq!(one.num("nets").unwrap(), 5.0);
        assert_eq!(one.num("len_med_um").unwrap(), 6.0);
        assert_eq!(one.num("len_p90_um").unwrap(), 10.0);
        assert_eq!(one.num("vias").unwrap(), 20.0);
        assert!((one.num("c_coupling_f").unwrap() - 3e-15).abs() < 1e-27);
        assert!((one.c_per_um().unwrap() - 0.2e-15).abs() < 1e-27);
        assert!((one.r_per_um().unwrap() - 40.0).abs() < 1e-9);
        let all = find(&r, DATA, ALL).unwrap();
        assert_eq!(all.num("loads").unwrap(), 15.0);
        let text = tsv("from a routed run\nline 2", &r);
        assert!(text.starts_with("# from a routed run\n# line 2\nset\tfanout\tnets"));
        let back = parse(&text).expect("parse");
        assert_eq!(back.len(), 3);
        assert_eq!(
            find(&back, DATA, "1").unwrap().num("len_med_um").unwrap(),
            6.0
        );
        assert!(find(&back, CLOCK, ALL).is_err());
        assert!(one.num("set").is_err() && one.num("x").is_err());
        assert!(parse("").is_err());
        assert!(parse(&text.replace("vias", "v")).is_err());
        assert!(parse(&text.replace("\t1.000000e1", "")).is_err());
    }
}
