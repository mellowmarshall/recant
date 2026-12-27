use super::{Atlas, SignoffAtlasError as Error, svg::Panel};
use crate::panel::text;
use recant_engine::spatial_thermal::Verdict;
use recant_sim::spatial_transient::TransientVerdict;

pub(super) struct Score {
    pub name: &'static str,
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub rule: &'static str,
}

impl Score {
    fn new(name: &'static str, rule: &'static str) -> Self {
        Self {
            name,
            rule,
            pass: 0,
            warn: 0,
            fail: 0,
        }
    }

    fn record(&mut self, failed: bool, warning: bool) {
        if failed {
            self.fail += 1;
        } else if warning {
            self.warn += 1;
        } else {
            self.pass += 1;
        }
    }
}

pub(super) fn scorecard(atlas: &Atlas) -> [Score; 3] {
    let d = &atlas.data;
    let mut thermal = Score::new(
        "Thermal",
        "Physical failure takes priority over an EDP penalty warning.",
    );
    for (r, &ratio) in d.thermal.iter().zip(&atlas.ratios) {
        thermal.record(r.verdict != Verdict::Pass, ratio > 1.0);
    }
    let mut aging = Score::new(
        "Aging",
        "Failed replay, thermal cutoff or short lifetime fails. Lost paired passes warn.",
    );
    for a in &d.aging {
        aging.record(
            a.eol != Some(TransientVerdict::Pass)
                || a.peak_c >= a.cutoff_c
                || a.mttf_years < d.mission_years,
            a.eol_pass < a.bol_pass,
        );
    }
    let mut schedule = Score::new(
        "Schedule",
        "An increase in either metric fails. A tie warns. Both must fall to pass.",
    );
    for s in &d.schedules {
        let (u, b) = (s.unbalanced, s.phase_balanced);
        schedule.record(
            b.papr > u.papr || b.variance_f2 > u.variance_f2,
            b.papr == u.papr || b.variance_f2 == u.variance_f2,
        );
    }
    [thermal, aging, schedule]
}

pub(super) fn render(atlas: &Atlas, scores: &[Score; 3]) -> Result<String, Error> {
    let rows = &atlas.data.schedules;
    let end = 110.0 + rows.len() as f64 * 76.0;
    let mut p = Panel::new(
        "schedule",
        end + 194.0,
        "Phase balancing · supply ripple and load variance",
        "Analytical estimates use one linear scale per metric. Lower values are better.",
    )?;
    p.headings(
        79.0,
        &[
            (28.0, "Placed benchmark"),
            (265.0, "Candidate"),
            (435.0, "Ripple PAPR"),
            (718.0, "Phase load variance (F²)"),
        ],
    );
    let loads = rows.iter().flat_map(|s| [s.unbalanced, s.phase_balanced]);
    let max_papr = loads.clone().map(|m| m.papr).fold(0.0, f64::max);
    let max_var = loads.map(|m| m.variance_f2).fold(0.0, f64::max);
    for (i, s) in rows.iter().enumerate() {
        let top = 110.0 + i as f64 * 76.0;
        p.divider(top - 19.0);
        p.row("schedules", i, &s.name);
        p.label(28.0, top, "name", &s.name, 30);
        for (key, load, class, y) in [
            ("unbalanced", s.unbalanced, "m1", top),
            ("phase_balanced", s.phase_balanced, "m0", top + 29.0),
        ] {
            p.doc.open("g", &[("data-candidate", &key)]);
            p.label(265.0, y, "candidate", key, 18);
            p.metric(435.0, y, "papr", load.papr);
            p.bar(535.0, y, 150.0, "track", "papr_scale")?;
            p.bar(535.0, y, 150.0 * (load.papr / max_papr), class, "papr")?;
            p.metric(718.0, y, "variance_f2", load.variance_f2);
            let fraction = if max_var == 0.0 {
                0.0
            } else {
                load.variance_f2 / max_var
            };
            p.bar(825.0, y, 164.0, "track", "variance_scale")?;
            p.bar(825.0, y, 164.0 * fraction, class, "variance_f2")?;
            p.doc.close();
        }
        p.doc.close();
    }
    text(&mut p.doc, 28.0, end + 6.0, "title", "Signoff scorecard");
    p.headings(
        end + 35.0,
        &[
            (28.0, "Domain"),
            (170.0, "Pass"),
            (237.0, "Warn"),
            (304.0, "Fail"),
            (382.0, "Screening rule"),
        ],
    );
    for (i, s) in scores.iter().enumerate() {
        let y = end + 68.0 + i as f64 * 42.0;
        p.divider(y - 19.0);
        p.row("scorecard", i, s.name);
        p.label(28.0, y, "name", s.name, 16);
        for (x, key, n) in [
            (170.0, "pass", s.pass),
            (237.0, "warn", s.warn),
            (304.0, "fail", s.fail),
        ] {
            p.field(x, y, key, &n, &n.to_string());
        }
        text(&mut p.doc, 382.0, y, "", s.rule);
        p.doc.close();
    }
    Ok(p.doc.finish())
}
