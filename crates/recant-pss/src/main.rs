#![doc = "Command-line interface to the four-phase PSS simulator."]
use std::env;

fn main() -> std::process::ExitCode {
    if env::args().nth(1).as_deref() == Some("--help") {
        println!(
            "recant-pss WORKSPACE fredkin|sram|array|asap7|xor|weak|mac-a|mac-b|row
  --live                 compare with ngspice 45.2
  --cold                 regenerate the LUT in WORKSPACE
  --intervals N          LUT intervals across nominal voltage span
  --steps N --cycles N   steps per cycle and live reference cycles
  --trough V             XOR or MAC clock minimum in [-0.25, 0]
  --deck FILE            extracted row, XOR or MAC deck
  --mos N                distinct array devices
  --columns N            couple array loads along rows and columns
  --seeds A,B            Fredkin words in 0..7
  --copies N --expanded  scale identical loads and expand live replicas
  --tank                 use autonomous resonant clocks
  --asta FILE            export a live single-tile characterization"
        );
        return std::process::ExitCode::SUCCESS;
    }
    match recant_pss::simulate(env::args().skip(1)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
