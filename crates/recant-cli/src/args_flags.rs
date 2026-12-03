use crate::{args_harness, args_lint, args_onnx, args_test};

pub(crate) fn flags(cmd: &str) -> &'static [&'static str] {
    match cmd {
        "check" => &["--json", "--prove", "--explain", "--budgets=", "--params="],
        "mir" => &["--opt"],
        "build" => &["-o=", "--opt", "--msize=", "--budgets="],
        "cost" => &["--lift=", "--json", "--budgets=", "--params="],
        "onnx" => args_onnx::FLAGS,
        "harness" => args_harness::FLAGS,
        "test" => args_test::FLAGS,
        "lint" => args_lint::FLAGS,
        "profile" => &[
            "--lift=",
            "--store=",
            "--fuel=",
            "--budget=",
            "--steps=",
            "--opt",
            "--json",
            "--energy",
            "--params=",
            "--cmos-ops=",
            "--cmos-rv32=",
        ],
        "analyze" => &[
            "--lift=",
            "--opt",
            "--store=",
            "--fuel=",
            "--budget=",
            "--steps=",
            "--json",
            "--params=",
            "--cmos-ops=",
            "--cmos-rv32=",
            "--deny-thermodynamic-loss",
        ],
        _ => &[
            "--opt",
            "--store=",
            "--backward",
            "--engine=",
            "--fuel=",
            "--budget=",
            "--steps=",
        ],
    }
}
