use super::{
    Error, Policy, Run, Schedule, Stats, chacha20_arx, chacha20_arx_inverse, fft8_q15, fir_q15,
    haar_lift, haar_lift_inverse, rev_transformer, rev_transformer_inverse,
};
use crate::fft::{self, Cq15};
use crate::qgemm::Lcg;
use crate::rev_transformer::{Config, RevTransformer};
use crate::{chacha20, fir, wavelet};
use alloc::{format, string::String, vec, vec::Vec};
use core::fmt::Write;

const CAPACITIES: [usize; 3] = [1, 2, 4];

struct Case {
    schedule: Schedule,
    forward: Stats,
    backward: Vec<(Policy, Stats)>,
}

struct Workload {
    name: &'static str,
    islands: &'static [&'static str],
    word: &'static str,
    cases: Vec<Case>,
}

impl Workload {
    fn new(name: &'static str, islands: &'static [&'static str], word: &'static str) -> Self {
        Self {
            name,
            islands,
            word,
            cases: Vec::new(),
        }
    }

    fn check<T: Eq>(&mut self, schedule: Schedule, run: Run<T>, golden: &T) -> Result<T, Error> {
        if run.output != *golden {
            return Err(Error::Parity(self.name));
        }
        self.cases.push(Case {
            schedule,
            forward: run.stats,
            backward: Vec::new(),
        });
        Ok(run.output)
    }

    fn reverse<T: Eq>(
        &mut self,
        initial: &T,
        inverse: impl Fn(Schedule) -> Result<Run<T>, Error>,
    ) -> Result<(), Error> {
        let case = self.cases.last_mut().expect("forward case");
        for policy in Policy::ALL {
            let run = inverse(Schedule {
                policy,
                ..case.schedule
            })?;
            if run.output != *initial {
                return Err(Error::Restoration(self.name));
            }
            case.backward.push((policy, run.stats));
        }
        Ok(())
    }

    fn min_live(&self) -> usize {
        self.cases
            .iter()
            .map(|c| c.schedule.capacity)
            .min()
            .expect("capacity sweep")
    }

    fn roundtrips(&self) -> usize {
        self.cases.iter().map(|c| c.backward.len()).sum()
    }
}

/// Completed parity and restoration checks. A failed check never yields a report.
pub struct Report(Vec<Workload>);

/// Compare deterministic inputs at capacities 1, 2 and 4 with all four policies.
/// Each reversible case also runs all four inverse schedules on its actual output.
#[inline]
pub fn verify() -> Result<Report, Error> {
    let mut fft = Workload::new(
        "fft8_q15",
        &["Ingress", "Stage0", "Stage1", "Stage2/Egress"],
        "Cq15",
    );
    let mut fir = Workload::new(
        "fir_q15",
        &["Input/Delay", "TapBankA + TapBankB", "Accum/Egress"],
        "i64",
    );
    let mut arx = Workload::new(
        "chacha20_arx",
        &["ColumnQR_01", "ColumnQR_23", "DiagQR_01", "DiagQR_23"],
        "u32",
    );
    let mut haar = Workload::new("haar_lift", &["Split", "Predict", "Update"], "i32");
    let mut net = Workload::new(
        "rev_transformer",
        &["Embed/Split", "AttnCoupling", "FfnCoupling", "Output"],
        "i8",
    );

    let mut rng = Lcg(2589);
    let signal = core::array::from_fn(|_| Cq15 {
        re: rng.next_i16(),
        im: rng.next_i16(),
    });
    let spectrum = fft::fft_q15(&signal);
    let taps = [32767, -16384, 8192, 12345, -32768];
    let samples: Vec<_> = (0..16).map(|_| rng.next_i16()).collect();
    let filtered = fir::filter(&taps, &samples);
    let key = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let initial = chacha20::initial_state(&key, 1, &nonce);
    let mut permuted = initial;
    chacha20::rounds(&mut permuted);
    let block = chacha20::block_words(&key, 1, &nonce);
    let wave = vec![
        0,
        0,
        -7,
        4,
        8,
        -3,
        -1,
        1,
        wavelet::MAX_INT_INPUT,
        -wavelet::MAX_INT_INPUT,
    ];
    let bands = wavelet::haar_forward_int(&wave);
    let config = Config {
        seq_len: 3,
        d_model: 4,
        num_heads: 2,
        ffn_dim: 7,
        num_layers: 3,
    };
    let model = RevTransformer::seeded(config, 42).map_err(|_| Error::InvalidInput)?;
    let tokens: Vec<_> = (0..2 * config.d_model * config.seq_len)
        .map(|_| rng.next_i8())
        .collect();
    let mut projected = tokens.clone();
    model
        .forward(&mut projected)
        .map_err(|_| Error::InvalidInput)?;

    for capacity in CAPACITIES {
        for policy in Policy::ALL {
            let schedule = Schedule { policy, capacity };
            fft.check(schedule, fft8_q15(&signal, schedule)?, &spectrum)?;
            fir.check(schedule, fir_q15(&taps, &samples, schedule)?, &filtered)?;
            let state = arx.check(schedule, chacha20_arx(initial, schedule)?, &permuted)?;
            if core::array::from_fn(|i| state[i].wrapping_add(initial[i])) != block {
                return Err(Error::Parity(arx.name));
            }
            arx.reverse(&initial, |s| chacha20_arx_inverse(state, s))?;
            let (low, detail) = haar.check(schedule, haar_lift(&wave, schedule)?, &bands)?;
            haar.reverse(&wave, |s| haar_lift_inverse(&low, &detail, s))?;
            let output = net.check(
                schedule,
                rev_transformer(&model, &tokens, schedule)?,
                &projected,
            )?;
            net.reverse(&tokens, |s| rev_transformer_inverse(&model, &output, s))?;
        }
    }
    Ok(Report(vec![fft, fir, arx, haar, net]))
}

fn stats_json(stats: &Stats) -> String {
    let mut out = format!(
        r#"{{"island_steps":{},"zero_residual":{},"channels":["#,
        stats.island_steps,
        stats.channels.iter().all(|ch| ch.occupancy == 0)
    );
    for (i, ch) in stats.channels.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        write!(
            out,
            r#"{{"transfers":{},"peak_occupancy":{},"max_burst":{},"stalls":{},"residual_words":{}}}"#,
            ch.transfers, ch.peak_occupancy, ch.max_burst, ch.stalls, ch.occupancy
        )
        .unwrap();
    }
    out.push_str("]}");
    out
}

fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        if ch < ' ' {
            write!(out, "\\u{:04x}", ch as u32).unwrap();
        } else {
            if "\\\"".contains(ch) {
                out.push('\\');
            }
            out.push(ch);
        }
    }
    out.push('"');
}

impl Report {
    /// Deterministic JSON. All names are fixed ASCII identifiers or island labels.
    #[inline]
    pub fn render_json(&self) -> String {
        let mut out = format!(
            r#"{{"forward_parity":{},"roundtrips":{},"workloads":["#,
            self.0.iter().map(|w| w.cases.len()).sum::<usize>(),
            self.0.iter().map(Workload::roundtrips).sum::<usize>()
        );
        for (i, w) in self.0.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str(r#"{"name":"#);
            json_string(&mut out, w.name);
            out.push_str(r#","word":"#);
            json_string(&mut out, w.word);
            out.push_str(r#","islands":["#);
            for (j, island) in w.islands.iter().enumerate() {
                if j != 0 {
                    out.push(',');
                }
                json_string(&mut out, island);
            }
            write!(
                out,
                r#"],"N_min_live":{},"forward_parity":{},"roundtrips":{},"runs":["#,
                w.min_live(),
                w.cases.len(),
                w.roundtrips()
            )
            .unwrap();
            for (j, case) in w.cases.iter().enumerate() {
                if j != 0 {
                    out.push(',');
                }
                write!(
                    out,
                    r#"{{"capacity":{},"policy":"{:?}","forward":{},"backward":["#,
                    case.schedule.capacity,
                    case.schedule.policy,
                    stats_json(&case.forward)
                )
                .unwrap();
                for (k, (policy, stats)) in case.backward.iter().enumerate() {
                    if k != 0 {
                        out.push(',');
                    }
                    write!(
                        out,
                        r#"{{"policy":"{policy:?}","stats":{}}}"#,
                        stats_json(stats)
                    )
                    .unwrap();
                }
                out.push_str("]}");
            }
            out.push_str("]}");
        }
        out.push_str("]}\n");
        out
    }

    /// Human-readable summary. Traffic vectors follow the forward channel order.
    #[inline]
    pub fn render_markdown(&self) -> String {
        let mut out = String::from("# Spatial golden workloads\n\n");
        out.push_str("Each capacity uses RoundRobin, ReverseRoundRobin, DrainConsumer and ProducerFirst. Each reversible run uses all four inverse policies. All channels end empty with cleared slots.\n\n");
        out.push_str("| Workload | Forward matches | Exact restorations | N_min_live | Word | Words per link per direction | Island steps per direction |\n|---|---:|---:|---:|---|---|---:|\n");
        for w in &self.0 {
            let stats = &w.cases[0].forward;
            let words: Vec<_> = stats.channels.iter().map(|c| c.transfers).collect();
            let pairs = w.roundtrips();
            let restored = if pairs == 0 {
                String::from("n/a")
            } else {
                format!("{pairs}/{}", CAPACITIES.len() * Policy::ALL.len().pow(2))
            };
            writeln!(
                out,
                "| `{}` | {}/{} | {} | {} | {} | {:?} | {} |",
                w.name,
                w.cases.len(),
                CAPACITIES.len() * Policy::ALL.len(),
                restored,
                w.min_live(),
                w.word,
                words,
                stats.island_steps
            )
            .unwrap();
        }
        out.push_str("\nN_min_live is the smallest tested capacity that completed. Each island step runs a local frame operation or moves one word at one endpoint. ChaCha20 checks the permutation and the RFC 8439 block. Reversal starts before the final state addition.\n");
        for w in &self.0 {
            writeln!(out, "\n## `{}`\n", w.name).unwrap();
            for (i, island) in w.islands.iter().enumerate() {
                if i != 0 {
                    out.push_str(" → ");
                }
                out.push_str(island);
            }
            out.push_str("\n\n");
            out.push_str("Forward measurements follow link order. The JSON includes each inverse run.\n\n| Slots | Policy | Peak occupancy | Max burst | Stalls |\n|---:|---|---|---|---|\n");
            for case in &w.cases {
                let channels = &case.forward.channels;
                let peaks: Vec<_> = channels.iter().map(|c| c.peak_occupancy).collect();
                let bursts: Vec<_> = channels.iter().map(|c| c.max_burst).collect();
                let stalls: Vec<_> = channels.iter().map(|c| c.stalls).collect();
                writeln!(
                    out,
                    "| {} | {:?} | {peaks:?} | {bursts:?} | {stalls:?} |",
                    case.schedule.capacity, case.schedule.policy
                )
                .unwrap();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn json_escapes_labels_and_preserves_unicode() {
        let mut report = super::verify().unwrap();
        let work = &mut report.0[0];
        work.name = "a\"b\\c";
        work.word = "\0\t\n\r\u{1f}";
        work.islands = &["α", "\"\\", ""];
        let json = report.render_json();
        assert!(json.contains(
            r#"{"name":"a\"b\\c","word":"\u0000\u0009\u000a\u000d\u001f","islands":["α","\"\\",""]"#
        ));
    }
}
