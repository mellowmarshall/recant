//! Which cells put the even harmonics on a rail (issue #383, item 1): the
//! block on the ideal target wave ([`crate::bank_cosim_jobs`]'s block run)
//! with every unit's rail taps read, so each unit's current on each rail
//! splits into its harmonics. A 2LAL stage at level `l` draws from a rail
//! in one of four relations ([`Side::of`]): through the channels of its
//! forward gate's T-gates on `φ̂_l` and its reverse gate's on `φ̂_{l+2}`,
//! and through the gates of its enables: the forward enable's NMOS on
//! `φ̂_{l−1}` and PMOS on `φ̌_{l−1} = φ̂_{l+3}`, the reverse enable's NMOS
//! on `φ̂_{l+3}` and PMOS on `φ̂_{l+7}`. Each run is stored (`<key>.tsv` in
//! the store, keyed by its deck).

use crate::bank::{Cx, ORDER};
use crate::bank_cosim::{Pattern, harmonics, span};
use crate::bank_cosim_jobs::Ctx;
use crate::bank_cosim_run::BLOCK_WAVES;
use crate::bank_cosim_sched::block_peak;
use crate::bank_cosim_wire as wire;
use crate::clocks::TICKS;
use crate::deck::Tools;
use crate::lal2_chain::{Kind, Op};
use crate::lal2_chain_run as cr;
use crate::lal2_prefix as px;
use crate::s2lal_tran::{Run, col, steered};
use crate::vdd_flavor::Cond;
use std::path::Path;

/// How a unit draws from a rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// `φ̂_l`: the forward gate's channels.
    Fwd,
    /// `φ̂_{l+2}`: the reverse gate's channels.
    Rev,
    /// `φ̂_{l+3}`: the forward enable's PMOS gate, the reverse enable's
    /// NMOS gate.
    Enable3,
    /// `φ̂_{l+7} = φ̂_{l−1}`: the forward enable's NMOS gate, the reverse
    /// enable's PMOS gate.
    Enable7,
    /// Any other phase.
    Other,
}

impl Side {
    /// The relation of rail `ph` to a unit at level `level`.
    pub fn of(level: isize, ph: usize) -> Side {
        match (ph as isize - level).rem_euclid(TICKS as isize) {
            0 => Side::Fwd,
            2 => Side::Rev,
            3 => Side::Enable3,
            7 => Side::Enable7,
            _ => Side::Other,
        }
    }
}

/// One unit's tap on one rail: its mean harmonics over the cycles.
#[derive(Debug, Clone, PartialEq)]
pub struct Tap {
    /// The unit.
    pub unit: String,
    /// Its function (`None`: a link or a driven port).
    pub op: Option<Op>,
    /// Its level.
    pub level: isize,
    /// The rail's phase.
    pub ph: usize,
    /// The current it draws, harmonics `0 ..= ORDER` (the mean over cycles
    /// 1 …), in the rail's reference, A.
    pub i: Vec<Cx>,
}

impl Tap {
    /// The relation of its rail to its level.
    pub fn side(&self) -> Side {
        Side::of(self.level, self.ph)
    }
}

/// The rail of a tap source `ph<p>…`.
fn phase_of(src: &str) -> Option<usize> {
    let d: String = src
        .strip_prefix("ph")?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    d.parse().ok()
}

/// The store key of the taps of deck `body` (pattern `name`) at `cond`
/// with the library at `models`: the deck and, for a corner or a card that
/// is not kept, the card ([`crate::bank_cosim_jobs::cond_deck`], issue #494).
pub fn taps_key(tools: &Tools, cond: Cond, name: &str, body: &str) -> Result<String, String> {
    let key_body = crate::bank_cosim_jobs::cond_deck(tools, cond, body)?;
    Ok(wire::key("even-taps", name, &key_body))
}

/// Every rail tap of the block of pattern `p` on the target wave of `cx`
/// (its cells as `cx` has them), through the store `dir`.
pub fn taps(cx: &Ctx, dir: &Path, p: Pattern) -> Result<Vec<Tap>, String> {
    let mut chain = px::chain(&p.waves(BLOCK_WAVES));
    chain.balanced = cx.balanced;
    let pair = &cx.bench.setup.pair;
    let t = &cx.timing;
    let body = cr::deck(&chain, pair, t, Some(&cx.wiring));
    let path = dir.join(format!(
        "{}.tsv",
        taps_key(cx.bench.tools(), cx.cond, p.name(), &body)?
    ));
    let built = chain.build(pair, Some(&cx.wiring));
    let info = |unit: &str| {
        let s = chain.signals.iter().find(|s| s.name == unit);
        let op = s.and_then(|s| match &s.kind {
            Kind::Stage { op, .. } => Some(*op),
            _ => None,
        });
        (op, s.map_or(0, |s| s.level))
    };
    if let Ok(text) = std::fs::read_to_string(&path) {
        return parse(&text, &info);
    }
    let n = chain.waves();
    let v = cr::vectors(&chain, t, &built.taps);
    let r = Run {
        title: &format!("even taps, {}", p.name()),
        temp: cx.bench.setup.temp,
        vdd: t.vdd,
        tstop: n as f64 * t.cycle(),
        tmax: cr::tmax(t),
        saved: Some(&[]),
    };
    let tab = crate::ngspice::sized(block_peak(n), || {
        steered(cx.bench.tools(), &r, &body, ("", ""), &v)
    })?
    .0;
    let time = col(&tab, "time")?;
    let mut out = String::new();
    for (unit, src, m) in &built.taps {
        let Some(ph) = phase_of(src) else {
            continue;
        };
        // the meter's current runs from the rail into the unit
        let i = col(&tab, &format!("i({m})"))?;
        let mut sum = vec![Cx::default(); ORDER + 1];
        for c in 1..n {
            let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
            let h = harmonics(&span(time, &[i], a, b), t, ph, ORDER);
            sum = sum.iter().zip(&h).map(|(x, y)| *x + *y).collect();
        }
        let nums: Vec<String> = sum
            .iter()
            .flat_map(|x| {
                let x = x.scale(1.0 / (n - 1) as f64);
                [x.re, x.im]
            })
            .map(|x| format!("{x:e}"))
            .collect();
        out.push_str(&format!("{unit}\t{ph}\t{}\n", nums.join("\t")));
    }
    std::fs::write(&path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&out, &info)
}

/// The taps of a stored run.
fn parse(text: &str, info: &dyn Fn(&str) -> (Option<Op>, isize)) -> Result<Vec<Tap>, String> {
    text.lines()
        .map(|l| {
            let w: Vec<&str> = l.split('\t').collect();
            let x: Vec<f64> = w[2..]
                .iter()
                .map(|s| s.parse().map_err(|e| format!("{l}: {e}")))
                .collect::<Result<_, _>>()?;
            if w.len() < 2 || x.len() != 2 * (ORDER + 1) {
                return Err(format!("a stored tap: {l}"));
            }
            let (op, level) = info(w[0]);
            Ok(Tap {
                unit: w[0].to_string(),
                op,
                level,
                ph: w[1].parse().map_err(|e| format!("{l}: {e}"))?,
                i: x.chunks(2).map(|c| Cx::new(c[0], c[1])).collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refit_card_moves_the_even_taps_key() {
        let dir = std::env::temp_dir().join(format!("recant-taps-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        use crate::bank_card_key::{sample_card, sample_tools};
        let a = sample_tools(&dir, "a", &sample_card(1.80), b"osdi");
        let b = sample_tools(&dir, "b", &sample_card(1.81), b"osdi");
        let k = |t: &Tools| taps_key(t, Cond::TYPICAL, "random", "deck\n").unwrap();
        assert_ne!(k(&a), k(&b));
        assert_ne!(k(&a), wire::key("even-taps", "random", "deck\n"));
        // another BSIM-CMG binary with the same card moves the key (#502)
        assert_ne!(
            k(&a),
            k(&sample_tools(&dir, "c", &sample_card(1.80), b"osdi 2"))
        );
    }

    #[test]
    fn a_rail_relates_to_a_level_by_its_phase_distance() {
        assert_eq!(Side::of(3, 3), Side::Fwd);
        assert_eq!(Side::of(3, 5), Side::Rev);
        assert_eq!(Side::of(3, 6), Side::Enable3);
        assert_eq!(Side::of(3, 2), Side::Enable7);
        assert_eq!(Side::of(-1, 7), Side::Fwd);
        assert_eq!(Side::of(9, 4), Side::Enable3);
        assert_eq!(Side::of(3, 7), Side::Other);
        assert_eq!(phase_of("ph3"), Some(3));
        assert_eq!(phase_of("ph12x"), Some(12));
        assert_eq!(phase_of("cl3"), None);
    }

    #[test]
    fn a_stored_tap_reads_back() {
        let nums: Vec<String> = (0..2 * (ORDER + 1)).map(|k| format!("{k}e-6")).collect();
        let text = format!("g_a\t5\t{}\n", nums.join("\t"));
        let info = |_: &str| (Some(Op::And), 3isize);
        let t = parse(&text, &info).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].ph, t[0].level, t[0].op), (5, 3, Some(Op::And)));
        assert_eq!(t[0].i[2], Cx::new(4e-6, 5e-6));
        assert_eq!(t[0].side(), Side::Rev);
        assert!(parse("g_a\t5\t1e-6\n", &info).is_err());
    }
}
