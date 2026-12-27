use super::*;

fn cases() -> Vec<BridgeSpec> {
    let mut cases = Vec::new();
    for link in LINKS {
        for (capacity, word_bits) in [(1, 1), (2, 8), (3, 13), (4, 16), (8, 32), (16, 32)] {
            let mut spec = bridge(link, capacity);
            spec.word_bits = word_bits;
            spec.allow_commit_horizon = capacity == 4 || capacity == 16;
            cases.push(spec);
        }
    }
    cases
}

#[test]
fn differential_traces_cover_all_transfers_and_both_credit_stalls() {
    for spec in cases() {
        let rtl = emit_bridge_verilog(&spec).unwrap();
        let tb = emit_bridge_testbench(&spec).unwrap();
        assert_eq!(rtl, emit_bridge_verilog(&spec).unwrap());
        assert_eq!(tb, emit_bridge_testbench(&spec).unwrap());
        assert!(rtl.contains("[I] UNCALIBRATED") && tb.contains("[I] UNCALIBRATED"));
        assert!(rtl.contains(&format!("module recant_spsc_bridge_{}(", spec.name)));
        assert_eq!(rtl.matches("endmodule").count(), 1);
        assert!(rtl.contains("write_slot == i"));
        assert!(rtl.contains("remove_word && read_slot == i"));
        assert!(tb.contains("{dut.slot_t[i], dut.slot_c[i]} !=="));
        assert!(tb.contains("dut.head !== h || dut.tail !== p || dut.count !== n"));
        let mut counts = [0; 32];
        let mut stalls = [0; 32];
        for args in tb
            .lines()
            .filter_map(|line| line.trim().strip_prefix("tick(5'b"))
        {
            let fields: Vec<_> = args.split(", ").collect();
            let op = usize::from_str_radix(fields[0], 2).unwrap();
            match fields[3] {
                "1" => {
                    assert!(op.is_power_of_two());
                    counts[op] += 1;
                }
                "0" => stalls[op] += 1,
                other => panic!("invalid acceptance {other}"),
            }
        }
        for op in [1, 2, 4, 8] {
            assert!(counts[op] > 2 * spec.capacity);
            assert!(stalls[op] > 0);
        }
        let discarded_on_reset = 1;
        assert_eq!(counts[1], counts[4] + counts[16] + discarded_on_reset);
        assert_eq!(counts[2], counts[8]);
        assert_eq!(counts[16] > 0, spec.allow_commit_horizon);
        assert!(stalls[3] > 0 && stalls[6] > 0);
        let last = tb.lines().rfind(|line| line.contains("tick(")).unwrap();
        let state = last.split(", ").skip(6).collect::<Vec<_>>();
        assert_eq!(&state[..3], &["0", "0", "0"]);
        assert_eq!(
            state[3].split_once("'b").unwrap().1,
            format!("{});", "0".repeat(2 * spec.word_bits * spec.capacity))
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Icarus Verilog: netlist bridge testbench"]
fn live_verilog_round_trips_and_detects_transfer_and_storage_faults() {
    use std::fs;
    use std::io::ErrorKind;
    use std::process::Command;
    for tool in ["iverilog", "vvp"] {
        match Command::new(tool).arg("-V").output() {
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            result => assert!(result.unwrap().status.success(), "{tool} -V failed"),
        }
    }
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir = std::env::temp_dir().join(format!("recant-bridge-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let temp = Temp(dir);
    let run = |module: &str, bench: &str, fault: Option<&str>| {
        fs::write(temp.0.join("bridge.v"), format!("{module}\n{bench}")).unwrap();
        let build = Command::new("iverilog")
            .current_dir(&temp.0)
            .args(["-g2001", "-Wall", "-o", "sim", "bridge.v"])
            .output()
            .unwrap();
        assert!(
            build.status.success() && build.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let sim = Command::new("vvp")
            .current_dir(&temp.0)
            .arg("sim")
            .output()
            .unwrap();
        assert!(
            sim.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&sim.stderr)
        );
        let log = String::from_utf8(sim.stdout).unwrap();
        assert_eq!(sim.status.success(), fault.is_none(), "{log}");
        assert_eq!(log.contains("PASS"), fault.is_none(), "{log}");
        if let Some(kind) = fault {
            assert!(log.contains(kind) && log.contains("mismatch"), "{log}");
        }
    };
    for spec in cases() {
        let module = emit_bridge_verilog(&spec).unwrap();
        let bench = emit_bridge_testbench(&spec).unwrap();
        run(&module, &bench, None);
        if spec.link == SyncWire && spec.capacity == 3 {
            let reject = |original: &str, replacement: &str, kind: &str| {
                let bad = module.replace(original, replacement);
                assert_ne!(bad, module, "{original}");
                run(&bad, &bench, Some(kind));
            };
            reject("remove_word && read_slot == i", "1'b0", "slot");
            reject("&(d_t ^ d_c)", "|(d_t ^ d_c)", "transfer");
            reject("&(d_t ^ d_c)", "d_t[0] ^ d_c[0]", "transfer");
            for credit in ["can_send", "can_unrecv"] {
                for check in ["&(d_t | d_c)", "~|(d_t & d_c)"] {
                    reject(
                        &format!("{credit} && rails_ok"),
                        &format!("{credit} && {check}"),
                        "transfer",
                    );
                }
            }
            for signal in ["accepted", "q_t", "q_c"] {
                reject(
                    &format!("assign {signal} = !rst && "),
                    &format!("assign {signal} = "),
                    "transfer",
                );
            }
        }
    }
}
