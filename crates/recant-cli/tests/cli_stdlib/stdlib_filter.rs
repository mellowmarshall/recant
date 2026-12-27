//! `std/filter.rc` (#1494): showcase smoke in Tier 1; full RFC 2083, YCoCg-R,
//! RCT, and Le Gall 5/3 sweeps in `stdlib_filter_sweep.rs` behind `opt-in`.

use crate::support::{examples_dir, recant};
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
#[path = "stdlib_filter_sweep.rs"]
mod sweep;

pub(super) const FUEL: [&str; 4] = ["--fuel", "10000000", "--budget", "10000000"];

pub(super) fn showcase() -> String {
    let path = examples_dir().join("../ed2027/filter_showcase.rc");
    path.to_str().unwrap().to_owned()
}

#[test]
fn stdlib_filter_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["check", &path],
        vec!["test", &path, "--engine", "both", "--opt"],
        vec!["cost", &path, "--zero-burn"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec!["run", &path, "--set", "prev[0]=0", "--round-trip"];
    args.extend(["--engine", "both"]);
    args.extend(FUEL);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(result.out.contains("engines: match"), "{result:?}");
    let cost = recant(&["cost", &path, "--zero-burn", "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 10, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}
