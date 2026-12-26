#![doc = "Compare three physical crossings on the scoped FFT records as JSON or Markdown."]

use recant_ast::runs::runs;
use recant_engine::gals_exec::IslandClock;
use recant_engine::gals_fft_demo::{Fft8Demo, FftMode};
use recant_engine::gals_wdm::InterconnectSpec::*;

const SOURCE: &str = include_str!("../../../spec/lang/examples/scoped/fft8_q15.rc");

fn main() -> Result<(), String> {
    let markdown = match std::env::args().nth(1).as_deref() {
        Some("markdown") => true,
        Some("json") | None => false,
        _ => return Err("expected json or markdown".into()),
    };
    let parsed = recant_syntax::parse_checked(SOURCE).map_err(|e| format!("{e:?}"))?;
    let module = recant_mir::lower::lower(&parsed).map_err(|e| format!("{e:?}"))?;
    let program = recant_mir::wf::check(&module).map_err(|e| format!("{e:?}"))?;
    let inputs = runs(SOURCE)
        .map_err(|e| format!("{e:?}"))?
        .into_iter()
        .map(|run| run.start[..16].try_into().expect("FFT operands"))
        .collect::<Vec<_>>();
    let demo = Fft8Demo::compile(&program, &inputs)?;
    let a = IslandClock {
        period_ps: 200,
        phase_ps: 0,
    };
    let b = IslandClock {
        period_ps: 300,
        phase_ps: 17,
    };
    let modes = [
        FftMode {
            name: "Lockstep".into(),
            clocks: [a, a],
            link: SynchronousWire,
        },
        FftMode {
            name: "RTWO SerDes".into(),
            clocks: [a, b],
            link: RtwoGalsSerDes {
                fifo_depth_words: 2,
                flight_time_ps: 1250,
                serdes_pj_per_bit: 0.5,
            },
        },
        FftMode {
            name: "WDM microcomb".into(),
            clocks: [a, b],
            link: WdmMicrocombLink {
                fifo_depth_words: 2,
                wavelength_lanes: 8,
                flight_time_ps: 1700,
                laser_comb_pj_per_bit: 0.125,
                eoe_tx_rx_pj_per_bit: 0.25,
            },
        },
    ];
    let report = demo
        .compare(&modes, 250_000)
        .map_err(|e| format!("{e:?}"))?;
    print!(
        "{}",
        if markdown {
            report.to_markdown()
        } else {
            report.to_json()
        }
    );
    Ok(())
}
