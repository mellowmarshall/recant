#![doc = "Formatter round trips of the `spec` programs outside `spec/lang/examples` (#9)."]

mod round_trip;

use round_trip::assert_source_round_trips;
use std::path::{Path, PathBuf};

fn spec(dir: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec")
        .join(dir)
}

#[test]
fn edition_2027_programs_and_modules_round_trip() {
    let root = spec("lang/ed2027");
    let programs = assert_source_round_trips(&root);
    let modules = root.join("modules");
    assert!(programs.iter().any(|(path, ..)| path.starts_with(&modules)));
    assert!(
        programs
            .iter()
            .any(|(path, ..)| path.parent() == Some(&root))
    );
}

#[test]
fn apps_round_trip() {
    assert_source_round_trips(&spec("apps"));
}

#[test]
fn bench_programs_round_trip() {
    assert_source_round_trips(&spec("bench"));
}

#[test]
fn io_and_arithmetic_programs_round_trip() {
    assert_source_round_trips(&spec("lang/io"));
    assert_source_round_trips(&spec("lang/arithmetic"));
}
