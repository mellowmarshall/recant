#![doc = "Exercise the public virtual lab binary."]
use serde_json::Value;
use std::process::Command;

#[test]
fn built_in_check_uses_native_catalog() {
    let output = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .arg("self-check")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["entries"], 16);
    assert_eq!(result["passed"], true);
}
