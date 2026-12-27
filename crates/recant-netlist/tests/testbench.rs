//! Evaluate emitted gate equations independently and exercise IEEE 1364 tools when installed.

use std::collections::HashMap;

use recant_mir::ir::Dir;
use recant_netlist::gates::Bit;
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BCAST_MUX4, KERNELS, MUX4, ROT_TOFFOLI4, TOFFOLI4, XOR4, checked,
    interpret,
};
use recant_netlist::netlist::{generate, of_kernel};
use recant_netlist::testbench::emit_verilog_testbench;

fn index(port: &str, prefix: &str) -> usize {
    port.strip_prefix(prefix)
        .unwrap()
        .strip_suffix(']')
        .unwrap()
        .parse()
        .unwrap()
}

fn run_model(model: &str, input: &[u32], width: usize) -> Vec<u32> {
    let mut wires = HashMap::new();
    let mut output = vec![0; input.len()];
    let mut assigned = 0;
    for line in model.trim().lines().skip(1) {
        let line = line.trim().strip_suffix(';').unwrap();
        let (dst, expr) = line.split_once(" = ").unwrap();
        let read = |s: &str| match s {
            "1'b0" => false,
            "1'b1" => true,
            _ => wires[s.trim_start_matches('~')] ^ s.starts_with('~'),
        };
        let tokens: Vec<_> = expr.split_whitespace().collect();
        let value = match tokens.as_slice() {
            [a] if a.starts_with("din[") => {
                let j = index(a, "din[");
                input[j / width] >> (j % width) & 1 == 1
            }
            [a] => read(a),
            [a, "&", b] => read(a) & read(b),
            [a, "^", b] => read(a) ^ read(b),
            [s, "?", a, ":", b] => {
                if read(s) {
                    read(a)
                } else {
                    read(b)
                }
            }
            _ => panic!("invalid assignment {line}"),
        };
        if let Some(wire) = dst.strip_prefix("wire ") {
            assert!(wires.insert(wire, value).is_none());
        } else {
            let j = index(dst, "assign dout[");
            assert_eq!(j, assigned);
            output[j / width] |= u32::from(value) << (j % width);
            assigned += 1;
        }
    }
    assert_eq!(assigned, width * input.len());
    output
}

fn parse_store(literal: &str, width: usize) -> Vec<u32> {
    literal
        .strip_prefix('{')
        .unwrap()
        .strip_suffix('}')
        .unwrap()
        .rsplit(", ")
        .map(|w| {
            let (bits, value) = w.split_once("'h").unwrap();
            assert_eq!(bits.parse::<usize>().unwrap(), width);
            u32::from_str_radix(value, 16).unwrap()
        })
        .collect()
}

#[test]
fn emitted_models_and_checks_match_the_interpreter_on_every_kernel() {
    for k in
        KERNELS
            .into_iter()
            .chain([ADDER2, AND4, XOR4, MUX4, BCAST_MUX4, TOFFOLI4, ROT_TOFFOLI4])
    {
        let (m, net) = of_kernel(&k).unwrap();
        let c = checked(&m).unwrap();
        let inputs = (k.vectors)();
        let emit = || emit_verilog_testbench(&net, &m, k.name, &inputs).unwrap();
        let code = emit();
        assert_eq!(code, emit());
        let parts: Vec<_> = code.split("endmodule\n").collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[3], "");
        let msb = net.width * net.vars.len() - 1;
        for (model, suffix) in [(parts[0], ""), (parts[1], "_inverse")] {
            assert_eq!(
                model.trim().lines().next().unwrap(),
                format!(
                    "module {}{suffix}(input [{msb}:0] din, output [{msb}:0] dout);",
                    k.name
                )
            );
        }
        let tb = parts[2];
        assert!(tb.contains(&format!("module tb_{};", k.name)));
        assert!(tb.contains(&format!("{} dut(.din(stimulus), .dout(forward));", k.name)));
        assert!(tb.contains(&format!(
            "{}_inverse undo(.din(forward), .dout(restored));",
            k.name
        )));
        assert!(tb.contains("integer errors = 0;"));
        assert!(tb.contains(&format!("PASS {} vectors", inputs.len())));
        assert!(tb.contains(&format!("FAIL {} vectors", inputs.len())));
        assert!(tb.ends_with("    $finish;\n  end\n"));
        assert_eq!(tb.matches("errors = errors + 1;").count(), 2 * inputs.len());
        let blocks: Vec<_> = tb.split("    stimulus = ").skip(1).collect();
        assert_eq!(blocks.len(), inputs.len());
        for (input, block) in inputs.iter().zip(blocks) {
            let mut lines = block.lines().map(str::trim);
            assert_eq!(
                parse_store(lines.next().unwrap().strip_suffix(';').unwrap(), k.width),
                *input
            );
            assert_eq!(lines.next(), Some("#1;"));
            let expected: Vec<_> = interpret(&c, Dir::Forward, input)
                .unwrap()
                .into_iter()
                .map(|w| w & net.mask())
                .collect();
            let observed = run_model(parts[0], input, k.width);
            assert_eq!(observed, expected);
            assert_eq!(run_model(parts[1], &observed, k.width), *input);
            for (bus, want) in [("forward", &expected), ("restored", input)] {
                let cond = lines.next().unwrap();
                let literal = cond
                    .strip_prefix(&format!("if ({bus} !== "))
                    .unwrap()
                    .strip_suffix(") begin")
                    .unwrap();
                assert_eq!(parse_store(literal, k.width), *want);
                assert_eq!(lines.next(), Some("errors = errors + 1;"));
                assert!(lines.next().unwrap().starts_with("$display("));
                assert_eq!(lines.next(), Some("end"));
            }
        }
    }
}

#[test]
fn full_width_literals_and_wiring_are_exact() {
    let m = ADDER.module().unwrap();
    let net = generate(&m, 32, &[]).unwrap();
    let code = emit_verilog_testbench(&net, &m, "_wide", &[vec![1, u32::MAX]]).unwrap();
    assert!(code.contains("if (forward !== {32'h0, 32'h1}) begin"));
    assert!(code.contains("if (restored !== {32'hffffffff, 32'h1}) begin"));
    let constants = generate(&m, 1, &[0, 1]).unwrap();
    let code = emit_verilog_testbench(&constants, &m, "ties", &[vec![0, 0]]).unwrap();
    assert!(code.contains("assign dout[1] = 1'b0;"));
}

#[test]
fn malformed_names_vectors_and_ports_are_rejected_before_evaluation() {
    let (m, n) = of_kernel(&XOR4).unwrap();
    let vectors = (XOR4.vectors)();
    for name in [
        "",
        "module",
        "always",
        "9bit",
        "a-b",
        "x); endmodule",
        "x\n$finish;",
        "λ",
        "a.b",
        "lal2_buf",
    ] {
        assert!(
            emit_verilog_testbench(&n, &m, name, &vectors).is_err(),
            "{name}"
        );
    }
    for bad in [
        vec![],
        vec![vec![0]],
        vec![vec![0, 0, 0, 0]],
        vec![vec![16, 0, 0]],
        vec![vec![0, 0, 1]],
    ] {
        assert!(emit_verilog_testbench(&n, &m, "dut", &bad).is_err());
    }
    let mut bad = n.clone();
    bad.mid[0].pop();
    assert!(emit_verilog_testbench(&bad, &m, "dut", &vectors).is_err());
    let mut bad = n.clone();
    bad.start[0][0] = Bit::Node {
        id: usize::MAX,
        inv: false,
    };
    assert!(emit_verilog_testbench(&bad, &m, "dut", &vectors).is_err());
    for reverse in [false, true] {
        let mut bad = n.clone();
        let port = if reverse { &mut bad.end } else { &mut bad.mid };
        port[0][0] = !port[0][0];
        let err = emit_verilog_testbench(&bad, &m, "dut", &vectors).unwrap_err();
        assert!(err.contains(if reverse {
            "reverse half"
        } else {
            "forward half"
        }));
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Icarus Verilog: netlist bridge testbench"]
fn icarus_checks_good_and_faulty_inverse_when_available() {
    use std::fs;
    use std::io::ErrorKind;
    use std::process::Command;
    for tool in ["iverilog", "vvp"] {
        if Command::new(tool)
            .arg("-V")
            .output()
            .is_err_and(|e| e.kind() == ErrorKind::NotFound)
        {
            return;
        }
    }
    let (m, n) = of_kernel(&ADDER2).unwrap();
    let code = emit_verilog_testbench(&n, &m, "adder2", &(ADDER2.every)()).unwrap();
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let path = std::env::temp_dir().join(format!("recant-verilog-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = TempDir(path);
    let simulate = |source: &str| {
        fs::write(dir.0.join("dut.v"), source).unwrap();
        let build = Command::new("iverilog")
            .current_dir(&dir.0)
            .args(["-g2005", "-Wall", "-s", "tb_adder2", "-o", "sim", "dut.v"])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let result = Command::new("vvp")
            .current_dir(&dir.0)
            .arg("sim")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let good = simulate(&code);
    let faulty = simulate(&code.replace(".din(forward)", ".din(~forward)"));
    assert!(good.contains("PASS 16 vectors") && !good.contains("FAIL"));
    assert!(faulty.contains("FAIL 16 vectors, 16 errors") && !faulty.contains("PASS"));
    assert!(faulty.contains("restored expected") && !faulty.contains("forward expected"));
}
