#![doc = "Run each reversible Transformer kernel on both CLI engines."]

#[path = "../../recant-netlist/tests/rev_transformer/cases.rs"]
mod cases;

use std::process::Command;

#[test]
fn reversible_transformer() {
    for kernel in cases::kernels() {
        let on_disk = std::fs::read_to_string(&kernel.path).unwrap();
        assert_eq!(on_disk, kernel.source, "{}", kernel.name);
        let input = kernel.inputs.last().unwrap();
        let store = input
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let output = Command::new(env!("CARGO_BIN_EXE_recant"))
            .arg("run")
            .arg(&kernel.path)
            .args([
                "--engine",
                "both",
                "--zero-burn",
                "--round-trip",
                "--store",
                &store,
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}: {output:?}", kernel.name);
        let report = String::from_utf8_lossy(&output.stdout);
        let want = (kernel.reference)(input);
        for engine in ["mir", "emu"] {
            let expected = format!("{engine}: {want:?}");
            assert!(report.lines().any(|line| line == expected), "{report}");
        }
        assert_eq!(report.matches("roundtrip: ok").count(), 2, "{report}");
        assert!(report.contains("engines: match"), "{report}");
    }
}
