#![doc = "Command-line interface to the four-phase PSS simulator."]
use std::env;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let codesign = args.first().map(String::as_str) == Some("codesign")
        && args.get(1).is_none_or(|s| s.starts_with('-'));
    if !codesign && args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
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
  --asta FILE            export a live single-tile characterization

recant-pss discover WORKSPACE fredkin|xor|weak|external [--deck FILE]
  --lab-root DIR         check DIR/lab.db for failed runs and DEAD rules
  --lab FILE             specify the database file directly
  Always excludes deep unshifted troughs. Uses WORKSPACE/lab.db if present.
  --budget N --top K     distinct proposals and live global finalists (64, 4)
  --steps N              screening steps per clock (192)
  --intervals N          BSIM intervals per 2 V (48, minimum 64 for weak SS)
  --deck FILE            use a supported extracted deck and its circuit name
  For external, supply a flat cell with title * pss VDD HZ ORBIT
  Mname d g s body pass|keeper|clamp|restore, Cname a b NUMBERf
  * bit false_node true_node phase binary_word (one digit per cycle)
  Use 0, vdd, ld, ldb, s0..s3 as ports. NMOS bodies go to 0, PMOS to vdd.
  Reports TT 27 C, SS -40 C and FF 125 C. Also verifies each rail/waveform class leader.
  Uses pass widths 280 to 700 nm, keeper widths 280 to 420 nm, weak clamp lengths
  600 to 1500 nm, troughs -250 to 0 mV and signed third harmonic up to 25%.

recant-pss codesign [--freq-mhz F] [--plane keepout|solid|both] [--lab-root DIR]
  Run from a GF180 discovery workspace with 48-interval Fredkin tables.
  The default is 10 MHz and both planes. The CMOS reference spans 1 to 100 MHz.
  Use 1 MHz with --plane keepout for the certified wound coils.
  Uses the local lab.db when present. An explicit DIR must contain lab.db."
        );
        return std::process::ExitCode::SUCCESS;
    }
    match recant_pss::simulate(args.into_iter()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
