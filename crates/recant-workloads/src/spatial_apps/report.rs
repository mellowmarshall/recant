use super::{
    Error, Link, Policy, Run, SCALE, Schedule, aead_island, auv_ekf_island, hetero_dsp_island,
    navigation_run, qconv_tile_island,
};
use crate::fft::{self, Cq15};
use crate::qconv::{self, Conv2dParams, Filter, QTensor};
use crate::qgemm::{GemmInput, Lcg};
use crate::quant::{Activation, requantize};
use crate::spatial_pipelines::{SpatialPipelineError as Fault, Stats};
use crate::{aead, crc32, fir, wavelet};
use alloc::{string::String, vec::Vec};
use core::fmt::Write;

struct Case {
    app: &'static str,
    schedule: Schedule,
    full: bool,
    stats: Stats,
    links: Vec<Link>,
    backward_steps: usize,
}

impl Case {
    fn stalls(&self) -> usize {
        self.stats.channels.iter().map(|c| c.stalls).sum()
    }

    fn peak(&self) -> usize {
        self.stats
            .channels
            .iter()
            .map(|c| c.peak_occupancy)
            .max()
            .unwrap_or(0)
    }

    fn throughput(&self) -> f64 {
        let transfers: usize = self.stats.channels.iter().map(|c| c.transfers).sum();
        transfers as f64 / (self.stats.island_steps + self.stalls()) as f64
    }

    fn policy(&self) -> &'static str {
        match self.schedule.policy {
            Policy::RoundRobin => "RoundRobin",
            Policy::DrainConsumer => "ConsumerFirst",
            Policy::ProducerFirst => "ProducerFirst",
            Policy::ReverseRoundRobin => "ReverseRoundRobin",
        }
    }
}

#[doc = "Verified Edition 2028 cases. A failed comparison never produces a report."]
pub struct Report {
    #[doc = "Optional label included in both formats."]
    pub title: String,
    cases: Vec<Case>,
}

impl Report {
    fn sweep<T: Eq>(
        &mut self,
        app: &'static str,
        full_depth: usize,
        golden: &T,
        run: impl Fn(Schedule) -> Result<Run<T>, Error>,
    ) -> Result<(), Error> {
        for capacity in [1, 2, 4, full_depth] {
            for policy in [
                Policy::RoundRobin,
                Policy::DrainConsumer,
                Policy::ProducerFirst,
            ] {
                let schedule = Schedule { capacity, policy };
                let result = run(schedule)?;
                if &result.output != golden {
                    return Err(Fault::Parity(app).into());
                }
                if result.stats.island_steps != result.backward_steps {
                    return Err(Fault::Restoration(app).into());
                }
                self.cases.push(Case {
                    app,
                    schedule,
                    full: capacity == full_depth,
                    stats: result.stats,
                    links: result.links,
                    backward_steps: result.backward_steps,
                });
            }
        }
        Ok(())
    }
}

#[doc = "Compare each depth and policy with the same independent golden output."]
pub fn verify() -> Result<Report, Error> {
    let mut report = Report {
        title: String::from("Spatial applications"),
        cases: Vec::new(),
    };
    let key = core::array::from_fn(|i| 0x80 + i as u8);
    let nonce = [7, 0, 0, 0, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47];
    let aad = [
        0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
    ];
    let packet = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    report.sweep(
        "aead_island",
        packet.len(),
        &aead::seal(&key, &nonce, &aad, packet),
        |s| aead_island(&key, &nonce, &aad, packet, s),
    )?;

    let (initial, fixes) = navigation_run();
    let mut golden = initial.clone();
    let ticks = fixes.map(|fix| {
        let tick = golden.tick(fix.measurement, fix.setpoint);
        super::Navigation {
            tick,
            state: golden.clone(),
        }
    });
    report.sweep("auv_ekf_island", 23, &ticks.to_vec(), |schedule| {
        let mut state = initial.clone();
        let mut output = Vec::new();
        let mut stats = Stats {
            island_steps: 0,
            channels: alloc::vec![Default::default(); 2],
        };
        let mut backward_steps = 0;
        let mut links = Vec::new();
        for fix in fixes {
            let run = auv_ekf_island(&state, fix, schedule)?;
            state = run.output.state.clone();
            output.push(run.output);
            links = run.links;
            backward_steps += run.backward_steps;
            stats.island_steps += run.stats.island_steps;
            for (sum, ch) in stats.channels.iter_mut().zip(run.stats.channels) {
                sum.transfers += ch.transfers;
                sum.stalls += ch.stalls;
                sum.peak_occupancy = sum.peak_occupancy.max(ch.peak_occupancy);
                sum.max_burst = sum.max_burst.max(ch.max_burst);
            }
        }
        Ok(Run {
            output,
            stats,
            backward_steps,
            links,
        })
    })?;

    let tile = GemmInput::tile();
    let (_, _, out) = tile.operands();
    let input = QTensor::new([1, 4, 4, 4], tile.a.clone(), tile.za);
    let filter = Filter {
        shape: [4, 2, 2, 4],
        data: tile.w.clone(),
    };
    let params = Conv2dParams {
        stride: [1, 2],
        pad: [0, 1, 1, 0],
    };
    let image = qconv::conv2d(&input, &filter, &tile.bias, &params, &out);
    report.sweep(
        "qconv_tile_island",
        image.data.len() / 4 * tile.k,
        &image,
        |s| qconv_tile_island(&input, &filter, &tile.bias, &params, &out, s),
    )?;

    let taps = [32767, -16384, 8192, 12345, -32768];
    let mut rng = Lcg(2649);
    let samples: Vec<_> = (0..32).map(|_| rng.next_i16()).collect();
    let signal: Vec<_> = fir::filter(&taps, &samples)
        .into_iter()
        .map(|re| Cq15 { re, im: 0 })
        .collect();
    let spectrum: Vec<_> = fft::fft_q15(&signal)
        .iter()
        .flat_map(|v| [v.re as i32, v.im as i32])
        .collect();
    let (low, detail) = wavelet::haar_forward_int(&spectrum);
    let bytes: Vec<_> = low
        .into_iter()
        .chain(detail)
        .map(|v| requantize(v, SCALE, 0, Activation::NONE) as u8)
        .collect();
    report.sweep(
        "hetero_dsp_island",
        spectrum.len(),
        &crc32::checksum_table(&bytes),
        |s| hetero_dsp_island(&taps, &samples, s),
    )?;
    Ok(report)
}

fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\u{1f}' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
}

fn markdown_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            _ if c.is_control() => out.push(' '),
            _ if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
}

impl Report {
    #[doc = "Deterministic RFC 8259 JSON, with per-link measurements in forward order."]
    pub fn render_json(&self) -> String {
        let mut out = String::from(r#"{"edition":"2028","title":"#);
        json_string(&mut out, &self.title);
        out.push_str(r#","throughput_unit":"transfers per forward attempt","runs":["#);
        for (i, case) in self.cases.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str(r#"{"application":"#);
            json_string(&mut out, case.app);
            write!(
                out,
                concat!(
                    r#","depth":{},"full":{},"policy":"{}","steps":{},"backward_steps":{},"#,
                    r#""throughput":{:.8},"stalls":{},"peak_occupancy":{},"#,
                    r#""bit_exact":true,"restored":true,"rollback_refused":true,"channels":["#
                ),
                case.schedule.capacity,
                case.full,
                case.policy(),
                case.stats.island_steps,
                case.backward_steps,
                case.throughput(),
                case.stalls(),
                case.peak()
            )
            .unwrap();
            for (j, (link, ch)) in case.links.iter().zip(&case.stats.channels).enumerate() {
                if j != 0 {
                    out.push(',');
                }
                write!(out, r#"{{"link":"{link:?}","transfers":{},"stalls":{},"peak_occupancy":{},"residual":{}}}"#,
                    ch.transfers, ch.stalls, ch.peak_occupancy, ch.occupancy).unwrap();
            }
            out.push_str("]}");
        }
        out.push_str("]}\n");
        out
    }

    #[doc = "A GFM table of measured attempts, peak FIFO use and verification results."]
    pub fn render_markdown(&self) -> String {
        let mut out = String::from("# ");
        markdown_text(&mut out, &self.title);
        out.push_str(" (Edition 2028)\n\nThroughput counts delivered words per forward operation or blocked attempt. Full depth holds the largest channel frame. AUV totals cover three ticks. All runs refused rollback after commit.\n\n");
        out.push_str("| Application | Depth | Policy | Steps | Throughput | Stalls | Peak occupancy | Bit exact | Restored |\n|---|---:|---|---:|---:|---:|---:|---|---|\n");
        for case in &self.cases {
            write!(out, "| `{}` | {}", case.app, case.schedule.capacity).unwrap();
            if case.full {
                out.push_str(" (full)");
            }
            writeln!(
                out,
                " | {} | {} | {:.8} | {} | {} | yes | yes |",
                case.policy(),
                case.stats.island_steps,
                case.throughput(),
                case.stalls(),
                case.peak()
            )
            .unwrap();
        }
        out
    }
}
