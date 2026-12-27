//! `std/checksum.rc` (#1471): showcase smoke in Tier 1; full vector sweeps
//! and 256-iteration fuzzing in `stdlib_checksum_sweep.rs` behind `opt-in`.

use crate::support::{examples_dir, recant};
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
#[path = "stdlib_checksum_sweep.rs"]
mod sweep;

pub(super) const FUEL: [&str; 4] = ["--fuel", "1000000", "--budget", "1000000"];

pub(super) fn showcase() -> String {
    examples_dir()
        .join("../ed2027/checksum_showcase.rc")
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn stdlib_checksum_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["check", &path],
        vec!["test", &path, "--engine", "both", "--opt"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec!["run", &path, "--set", "crc8=0", "--round-trip"];
    args.extend(["--engine", "both"]);
    args.extend(FUEL);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(
        result
            .out
            .contains("mir: [244, 10673, 240, 200, 920, 4582, 122, 126,"),
        "{result:?}"
    );
    let cost = recant(&["cost", &path, "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 13, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}
