#![doc = "Emit deterministic JSON or Markdown signoff reports for GF180MCU R4LAL-Q2."]

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use recant_spice::gf180_r4lal::{
    CmosControlSpec, Gf180Pdk, R4lalSpec, evaluate_suite, suite_to_json, suite_to_markdown,
};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let live = args.iter().any(|a| a == "--live");
    let markdown = args.iter().any(|a| a == "--markdown");
    let pdk = if live {
        match Gf180Pdk::locate() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        Gf180Pdk::symbolic(&PathBuf::from("pdk/gf180mcuD/models/ngspice"))
    };
    let r4lal = [R4lalSpec::nominal_1p9v_q80(), R4lalSpec::nominal_1p8v_q80()];
    let cmos = [
        CmosControlSpec::nominal("cmos_1p2v", 1.2),
        CmosControlSpec::nominal("cmos_1p9v", 1.9),
        CmosControlSpec::nominal("cmos_2p5v", 2.5),
    ];
    match evaluate_suite(&r4lal, &cmos, &pdk, live) {
        Ok(suite) => {
            if markdown {
                print!("{}", suite_to_markdown(&suite));
            } else {
                print!("{}", suite_to_json(&suite));
            }
            if live && !suite.all_live_passed() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
