//! `--baseline`: load a saved `recant.bench.v1` snapshot and compare the
//! deterministic counts of this run with it; wall-clock latency is
//! reported but never gated.

use super::baseline_json::{Json, parse};
use super::render::unit;
use super::{Measured, engine_name};
use crate::args::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    variant: String,
    engine: Engine,
    total: u64,
    burns: u64,
    code_words: u64,
    ancillas: u64,
    spills: u64,
    median_ns: u64,
}

#[doc = "A validated baseline snapshot."]
pub(crate) struct Loaded {
    file: String,
    entries: Vec<Entry>,
}

#[doc = "One deterministic count, baseline against current."]
pub(crate) struct Metric {
    pub baseline: u64,
    pub current: u64,
    pub delta: i64,
    #[doc = "`None` when the baseline is 0."]
    pub delta_pct: Option<f64>,
}

#[doc = "One `(variant, engine)` measurement against its baseline entry."]
pub(crate) struct Comparison {
    pub variant: &'static str,
    pub engine: Engine,
    pub total: Metric,
    pub burns: Metric,
    #[doc = "PISA-T only: code words, ancillas and spills."]
    pub emu: Option<[Metric; 3]>,
    pub median_ns: (u64, u64),
    #[doc = "Baseline median over current median; `None` when the current median is 0 ns."]
    pub speedup: Option<f64>,
}

#[doc = "A deterministic count that grew past the threshold."]
pub(crate) struct Regression {
    pub variant: &'static str,
    pub engine: Engine,
    pub metric: String,
    pub baseline: u64,
    pub current: u64,
    pub delta: i64,
    pub delta_pct: Option<f64>,
}

#[doc = "The whole comparison of a run with its baseline."]
pub(crate) struct Compared {
    pub file: String,
    #[doc = "The gate's threshold; `None` without `--fail-on-regression`."]
    pub threshold: Option<f64>,
    pub comparisons: Vec<Comparison>,
    pub regressions: Vec<Regression>,
}

fn engine(s: &str) -> Option<Engine> {
    match s {
        "mir" => Some(Engine::Mir),
        "emu" => Some(Engine::Emu),
        _ => None,
    }
}

fn entry(i: usize, r: &Json) -> Result<Entry, String> {
    let at = format!("results[{i}]");
    let field = |k: &str| r.get(k).ok_or(format!("{at}: missing `{k}`"));
    let variant = field("variant")?
        .str()
        .ok_or(format!("{at}: `variant` is not a string"))?
        .to_string();
    let engine = field("engine")?
        .str()
        .and_then(engine)
        .ok_or(format!("{at}: `engine` is not \"mir\" or \"emu\""))?;
    let counts = field("counts")?;
    let count = |k: &str| {
        counts
            .get(k)
            .ok_or(format!("{at}: missing `counts.{k}`"))?
            .u64()
            .ok_or(format!("{at}: `counts.{k}` is not a non-negative integer"))
    };
    let emu = |k: &str| match engine {
        Engine::Emu => count(k),
        Engine::Mir | Engine::Native => Ok(0),
    };
    let median_ns = field("timing")?
        .get("median_ns")
        .and_then(Json::u64)
        .ok_or(format!(
            "{at}: `timing.median_ns` is missing or not a non-negative integer"
        ))?;
    Ok(Entry {
        total: count(&format!("total_{}", unit(engine)))?,
        burns: count("burns")?,
        code_words: emu("code_words")?,
        ancillas: emu("ancillas")?,
        spills: emu("spills")?,
        median_ns,
        variant,
        engine,
    })
}

#[doc = "Read and validate the snapshot at `file` for a run in `mode`."]
pub(crate) fn load(file: &str, text: &str, mode: &str) -> Result<Loaded, String> {
    let at = |why: String| format!("baseline {file}: {why}");
    let doc = parse(text).map_err(at)?;
    if !matches!(doc, Json::Obj(_)) {
        return Err(at("not a JSON object".into()));
    }
    match doc.get("schema").and_then(Json::str) {
        Some("recant.bench.v1") => {}
        _ => return Err(at("`schema` is not \"recant.bench.v1\"".into())),
    }
    match doc.get("mode").and_then(Json::str) {
        Some(m) if m == mode => {}
        Some(m) => return Err(at(format!("mode `{m}` does not match this run's `{mode}`"))),
        None => return Err(at("`mode` is missing or not a string".into())),
    }
    let Some(Json::Arr(results)) = doc.get("results") else {
        return Err(at("`results` is missing or not an array".into()));
    };
    let mut entries: Vec<Entry> = Vec::new();
    for (i, r) in results.iter().enumerate() {
        let e = entry(i, r).map_err(at)?;
        if entries
            .iter()
            .any(|o| o.variant == e.variant && o.engine == e.engine)
        {
            return Err(at(format!(
                "duplicate result ({}, {})",
                e.variant,
                engine_name(e.engine)
            )));
        }
        entries.push(e);
    }
    Ok(Loaded {
        file: file.to_string(),
        entries,
    })
}

impl Loaded {
    fn find(&self, variant: &str, e: Engine) -> Result<&Entry, String> {
        self.entries
            .iter()
            .find(|o| o.variant == variant && o.engine == e)
            .ok_or_else(|| {
                format!(
                    "baseline {}: no result for ({variant}, {})",
                    self.file,
                    engine_name(e)
                )
            })
    }

    #[doc = "Require an entry for each planned `(variant, engine)`."]
    pub(crate) fn require(&self, planned: &[(&str, Engine)]) -> Result<(), String> {
        planned
            .iter()
            .try_for_each(|(v, e)| self.find(v, *e).map(|_| ()))
    }

    #[doc = "Compare `results` with the snapshot; `threshold` is the gate's percentage, if any."]
    pub(crate) fn compare(
        &self,
        results: &[Measured],
        threshold: Option<f64>,
    ) -> Result<Compared, String> {
        let mut comparisons = Vec::new();
        let mut regressions = Vec::new();
        let limit = threshold.unwrap_or(0.0);
        for m in results {
            let b = self.find(m.variant, m.engine)?;
            let c = &m.counts;
            let total = format!("total_{}", unit(m.engine));
            let mut gated = vec![
                (total, b.total, c.total()),
                ("burns".into(), b.burns, c.burns),
            ];
            if m.engine == Engine::Emu {
                gated.push(("code_words".into(), b.code_words, c.code_words));
                gated.push(("ancillas".into(), b.ancillas, c.ancillas.into()));
                gated.push(("spills".into(), b.spills, c.spills.into()));
            }
            for (metric, base, cur) in &gated {
                if regressed(*base, *cur, limit) {
                    let d = metric_of(*base, *cur);
                    regressions.push(Regression {
                        variant: m.variant,
                        engine: m.engine,
                        metric: metric.clone(),
                        baseline: *base,
                        current: *cur,
                        delta: d.delta,
                        delta_pct: d.delta_pct,
                    });
                }
            }
            let cur_median = m.stats.median_ns;
            comparisons.push(Comparison {
                variant: m.variant,
                engine: m.engine,
                total: metric_of(b.total, c.total()),
                burns: metric_of(b.burns, c.burns),
                emu: (m.engine == Engine::Emu).then(|| {
                    [
                        metric_of(b.code_words, c.code_words),
                        metric_of(b.ancillas, c.ancillas.into()),
                        metric_of(b.spills, c.spills.into()),
                    ]
                }),
                median_ns: (b.median_ns, cur_median),
                speedup: (cur_median > 0)
                    .then(|| b.median_ns as f64 / cur_median as f64)
                    .filter(|s| s.is_finite()),
            });
        }
        Ok(Compared {
            file: self.file.clone(),
            threshold,
            comparisons,
            regressions,
        })
    }
}

fn metric_of(base: u64, cur: u64) -> Metric {
    let delta = (i128::from(cur) - i128::from(base)).clamp(i64::MIN.into(), i64::MAX.into()) as i64;
    Metric {
        baseline: base,
        current: cur,
        delta,
        delta_pct: (base > 0).then(|| delta as f64 * 100.0 / base as f64),
    }
}

#[doc = "A count regressed: it grew from 0, or grew by more than `limit` percent (any growth at 0%)."]
fn regressed(base: u64, cur: u64, limit: f64) -> bool {
    match (base, cur) {
        _ if cur <= base => false,
        (0, _) => true,
        _ if limit == 0.0 => true,
        _ => (cur - base) as f64 * 100.0 / base as f64 > limit,
    }
}
