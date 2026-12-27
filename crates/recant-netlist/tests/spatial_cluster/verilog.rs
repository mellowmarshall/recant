use super::*;
use std::{fs, io::ErrorKind, path::Path, process::Command};

fn faulted_commit(cluster: &SpatialCluster, initial: &SpatialState, tb: &str) -> String {
    let mut sim = ClusterSim::new(cluster, initial).unwrap();
    assert!(sim.tick(false).unwrap());
    let channel = ChannelId(0);
    let site = FaultSite::Bridge(channel, 0, 0);
    let bit = sim.state().unwrap().channels[&channel][0] & 1 != 0;
    sim.inject(site, false, false).unwrap();
    assert_eq!(sim.tick(false), Err(Error::Rail(site, false, false)));
    assert_eq!(sim.cycles(), 1);
    assert_eq!(sim.locked(), None);
    sim.inject(site, bit, !bit).unwrap();
    assert!(sim.tick(true).unwrap());
    assert!(sim.restored(initial).unwrap());

    let (before_commit, _) = tb.split_once("if (dut.c0_commit").unwrap();
    format!(
        r#"{before_commit}dut.fifo_c0.slot_t[0][0] = 0;
    dut.fifo_c0.slot_c[0][0] = 0;
    #1;
    if ({{dut.c0_commit, dut.c0_accepted, dut.bad, dut.retire}} !== 4'b1110)
      $fatal(1, "expected a faulted commit");
    repeat (2) begin
      clk = 1; #1;
      if (dut.pc !== 1 || dut.fault !== 1 || dut.locked !== 0)
        $fatal(1, "pc=%d fault=%b locked=%b", dut.pc, dut.fault, dut.locked);
      clk = 0; #1;
    end
    $display("PASS"); $finish(0);
  end
endmodule
"#
    )
}

fn run_bench(dir: &Path, name: &str, rtl: &str, tb: &str) {
    fs::write(dir.join("cluster.v"), format!("{rtl}\n{tb}")).unwrap();
    let build = Command::new("iverilog")
        .current_dir(dir)
        .args(["-g2001", "-Wall", "-o", "sim", "cluster.v"])
        .output()
        .unwrap();
    assert!(
        build.status.success() && build.stderr.is_empty(),
        "{name}: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new("vvp")
        .current_dir(dir)
        .arg("sim")
        .output()
        .unwrap();
    assert!(
        run.status.success() && run.stderr.is_empty() && run.stdout.starts_with(b"PASS\n"),
        "{name}: {run:?}"
    );
}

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
            if available {
                run_bench(&dir, name, &rtl, &tb);
            }
            if name == "commit" && n == 1 {
                let fault_tb = faulted_commit(&c, &initial, &tb);
                if available {
                    run_bench(&dir, "faulted_commit", &rtl, &fault_tb);
                }
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
