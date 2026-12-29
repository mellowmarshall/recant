use crate::{
    Result,
    case::{Case, Stimulus},
    metrology::{Cycle, Logic, Word, crossings, read, state},
    raw::Trace,
};
use serde::Serialize;

#[derive(Default, Serialize)]
pub(crate) struct Return {
    pub gate_events: usize,
    pub forward_steps: usize,
    pub reverse_steps: usize,
    pub home_words: Option<Word>,
    pub return_words: Option<Word>,
    pub return_us: Option<f64>,
    pub returned_home: bool,
}

pub(crate) fn measured(
    t: &Trace,
    peaks: &[Option<f64>],
    when: f64,
    period: f64,
    vdd: f64,
) -> Result<(Return, Option<usize>)> {
    let mut result = Return {
        gate_events: 1,
        ..Return::default()
    };
    let known = peaks
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|v| (i, v)));
    let Some((turn, _)) = known
        .clone()
        .min_by(|a, b| (a.1 - when).abs().total_cmp(&(b.1 - when).abs()))
    else {
        return Ok((result, None));
    };
    let before = known.clone().find(|x| x.1 < when - 0.2 * period);
    let after = known.rev().find(|x| x.1 > when + 0.2 * period);
    let (Some((start, first)), Some((last, _))) = (before, after) else {
        return Ok((result, Some(turn)));
    };
    result.forward_steps = turn - start;
    result.reverse_steps = last - turn;
    let home = read(t, first, vdd)?;
    result.home_words = Some(home.word);
    if result.forward_steps > 0
        && let Some(&Some(end)) = peaks.get(turn + result.forward_steps)
        && end > when + 0.2 * period
    {
        let r = read(t, end, vdd)?;
        result.return_words = Some(r.word);
        result.return_us = Some(1e6 * end);
        result.returned_home = home.bad == 0 && r.bad == 0 && r.word == home.word;
    }
    Ok((result, Some(turn)))
}

pub(crate) fn direction(
    t: &Trace,
    c: &Case,
    rows: &[Cycle],
    released: bool,
) -> Result<(Return, Option<Logic>)> {
    let flips = crossings(t, "gate", c.vdd / 2., true, c.enable_s)?;
    if !released || flips.len() != 1 {
        return Ok((
            Return {
                gate_events: flips.len(),
                ..Return::default()
            },
            None,
        ));
    }
    let period = 1. / c.freq_hz;
    let peaks: Vec<_> = rows.iter().map(|r| r.peak).collect();
    let (result, turn) = measured(t, &peaks, flips[0], period, c.vdd)?;
    let Some(turn) = turn else {
        return Ok((result, None));
    };
    let mut logic = Logic::default();
    for (i, p) in peaks.iter().enumerate() {
        let Some(time) = p else {
            continue;
        };
        let r = read(t, *time, c.vdd)?;
        if logic.first.is_none() {
            logic.first = Some(if c.stimulus == Stimulus::AllZero {
                0
            } else {
                (0..48).find(|&n| state(n) == r.word).unwrap_or(0)
            });
        }
        if (time - flips[0]).abs() > 0.2 * period {
            let step = turn as isize - i.abs_diff(turn) as isize;
            logic.record(r, c.stimulus, step);
        }
    }
    Ok((result, Some(logic)))
}
