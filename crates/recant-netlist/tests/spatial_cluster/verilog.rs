use super::*;
use std::{fs, io::ErrorKind, process::Command};

#[test]
fn standalone_benches_check_rails_every_cycle() {
    let mut available = true;
    for tool in ["iverilog", "vvp"] {
        match Command::new(tool).arg("-V").output() {
            Err(e) if e.kind() == ErrorKind::NotFound => available = false,
            result => assert!(result.unwrap().status.success()),
        }
    }
    let dir = std::env::temp_dir().join(format!("recant-cluster-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for n in [1, 2, 4] {
        for (name, p, initial) in networks::cases(n) {
            let c = compile(name, &p).unwrap();
            let rtl = c.verilog().unwrap();
            let tb = c.testbench(&initial).unwrap();
            assert!(rtl.contains(&format!("module recant_spatial_cluster_{name}(")));
            assert!(
                rtl.contains("always @(posedge clk) locked <= rst ? 0 : locked || commit_now;")
            );
            assert!(rtl.contains("back ? (!locked && pc != 0)"));
            assert!(rtl.contains(".d_c(c0_d_f)") && rtl.contains(".q_c(c0_q_f)"));
            assert!(tb.contains("dut.fifo_c0.slot_c[0]"));
            assert_eq!(tb, c.testbench(&initial).unwrap());
            if !available {
                continue;
            }
            fs::write(dir.join("cluster.v"), format!("{rtl}\n{tb}")).unwrap();
            let build = Command::new("iverilog")
                .current_dir(&dir)
                .args(["-g2001", "-Wall", "-o", "sim", "cluster.v"])
                .output()
                .unwrap();
            assert!(
                build.status.success() && build.stderr.is_empty(),
                "{name}: {}",
                String::from_utf8_lossy(&build.stderr)
            );
            let run = Command::new("vvp")
                .current_dir(&dir)
                .arg("sim")
                .output()
                .unwrap();
            assert!(
                run.status.success() && run.stderr.is_empty() && run.stdout.starts_with(b"PASS\n"),
                "{name}: {run:?}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
