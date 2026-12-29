#![doc = "Committed live ngspice 45.2 GF180MCU BSIM4 verification for R4LAL-2W forward, reverse, scratch, and recovery."]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use recant_netlist::kernels::{ADDER2, ROT_TOFFOLI4};
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::r4lal::R4lalNetlist;
use recant_netlist::r4lal_lower::{lower_kernel_r4lal, lower_rev_circuit_r4lal};
use recant_netlist::r4lal_spice::emit_r4lal_spice_testbench;
use recant_spice::asap7::tools_dir;
use recant_spice::gf180_r4lal::Gf180Pdk;

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct LiveSimTools {
    ngspice: PathBuf,
    pdk_header: String,
}

fn locate_live_tools() -> Result<LiveSimTools, String> {
    let ngspice = tools_dir().join("bin/ngspice");
    if !ngspice.is_file() {
        return Err(format!("missing ngspice binary at {}", ngspice.display()));
    }
    let pdk = Gf180Pdk::locate().map_err(|e| format!("missing pinned GF180MCU PDK: {e}"))?;
    let pdk_header = format!(
        ".include {}\n.param sw_stat_global=0 sw_stat_mismatch=0\n.lib {} typical\n",
        pdk.design.display(),
        pdk.models.display()
    );
    Ok(LiveSimTools {
        ngspice,
        pdk_header,
    })
}

fn make_temp_dir(tag: &str) -> TempDirGuard {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "recant-r4lal-live-{tag}-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    TempDirGuard(dir)
}

fn parse_meas(stdout: &str) -> BTreeMap<String, f64> {
    let mut vals = BTreeMap::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        if !key.starts_with("v_") && !key.starts_with("e_") {
            continue;
        }
        if let Some(tok) = rhs.split_whitespace().next()
            && let Ok(v) = tok.parse::<f64>()
        {
            vals.insert(key.to_string(), v);
        }
    }
    vals
}

fn run_deck(
    tools: &LiveSimTools,
    dir: &TempDirGuard,
    stem: &str,
    deck: &str,
) -> BTreeMap<String, f64> {
    let path = dir.0.join(format!("{stem}.cir"));
    fs::write(&path, deck).expect("write deck");
    let out = Command::new(&tools.ngspice)
        .arg("-b")
        .arg(&path)
        .output()
        .expect("run ngspice");
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success(),
        "ngspice failed for {stem}: {combined}"
    );
    parse_meas(&combined)
}

fn decode_rail_bits(
    vals: &BTreeMap<String, f64>,
    prefix: &str,
    count: usize,
    stem: &str,
) -> Vec<bool> {
    let mut bits = Vec::with_capacity(count);
    for i in 0..count {
        let vh = *vals
            .get(&format!("v_{prefix}_{i}_h"))
            .unwrap_or_else(|| panic!("{stem}: missing v_{prefix}_{i}_h"));
        let vl = *vals
            .get(&format!("v_{prefix}_{i}_l"))
            .unwrap_or_else(|| panic!("{stem}: missing v_{prefix}_{i}_l"));
        if vh > 1.7 && vl < 0.2 {
            bits.push(true);
        } else if vl > 1.7 && vh < 0.2 {
            bits.push(false);
        } else {
            panic!("{stem}: degraded rail on {prefix}_{i}: vh={vh:.4}V vl={vl:.4}V");
        }
    }
    bits
}

fn recovery_eta(vals: &BTreeMap<String, f64>) -> (f64, f64, f64) {
    let e_net: f64 = (0..4)
        .map(|k| *vals.get(&format!("e_net_p{k}")).unwrap_or(&0.0))
        .sum();
    let e_del: f64 = (0..4)
        .map(|k| *vals.get(&format!("e_del_p{k}")).unwrap_or(&0.0))
        .sum();
    let eta = if e_del > 0.0 {
        1.0 - e_net / e_del
    } else {
        0.0
    };
    (e_del, e_net, eta)
}

fn pack_bits(net: &R4lalNetlist, words: &[u32]) -> Vec<bool> {
    let mut bits = Vec::with_capacity(net.inputs.len());
    for &w in words {
        for b in 0..net.width {
            bits.push(((w >> b) & 1) == 1);
        }
    }
    bits
}

fn verify_fwd_rev_vector(
    tools: &LiveSimTools,
    dir: &TempDirGuard,
    net: &R4lalNetlist,
    tag: &str,
    in_words: &[u32],
    min_eta: f64,
) {
    let out_words = net.simulate(in_words).expect("net sim");
    let in_bits = pack_bits(net, in_words);
    let out_bits = pack_bits(net, &out_words);

    let fwd_deck =
        emit_r4lal_spice_testbench(net, tag, &tools.pdk_header, 1.9, 1.0e6, false, &in_bits)
            .expect("fwd deck");
    let fwd_vals = run_deck(tools, dir, &format!("{tag}_fwd"), &fwd_deck);
    let got_out = decode_rail_bits(&fwd_vals, "out", out_bits.len(), &format!("{tag}_fwd"));
    assert_eq!(got_out, out_bits, "{tag} forward output mismatch");
    if !net.scratch_outputs.is_empty() {
        let got_scr = decode_rail_bits(
            &fwd_vals,
            "scr_out",
            net.scratch_outputs.len(),
            &format!("{tag}_fwd"),
        );
        assert!(
            got_scr.iter().all(|&b| !b),
            "{tag} forward scratch not 0: {got_scr:?}"
        );
    }
    let (del_fwd, net_fwd, eta_fwd) = recovery_eta(&fwd_vals);
    assert!(
        eta_fwd >= min_eta,
        "{tag} forward recovery {:.2}% < {:.2}%",
        eta_fwd * 100.0,
        min_eta * 100.0
    );

    let rev_deck =
        emit_r4lal_spice_testbench(net, tag, &tools.pdk_header, 1.9, 1.0e6, true, &out_bits)
            .expect("rev deck");
    let rev_vals = run_deck(tools, dir, &format!("{tag}_rev"), &rev_deck);
    let got_in = decode_rail_bits(&rev_vals, "in", in_bits.len(), &format!("{tag}_rev"));
    assert_eq!(got_in, in_bits, "{tag} reverse restoration mismatch");
    if !net.scratch_inputs.is_empty() {
        let got_scr = decode_rail_bits(
            &rev_vals,
            "scr_in",
            net.scratch_inputs.len(),
            &format!("{tag}_rev"),
        );
        assert!(
            got_scr.iter().all(|&b| !b),
            "{tag} reverse scratch not 0: {got_scr:?}"
        );
    }
    let (del_rev, net_rev, eta_rev) = recovery_eta(&rev_vals);
    println!(
        "LIVE_NGSPICE {tag:14} | fwd E_del={:7.2}fJ E_net={:6.2}fJ eta={:5.2}% | rev E_del={:7.2}fJ E_net={:6.2}fJ eta={:5.2}%",
        del_fwd * 1e15,
        net_fwd * 1e15,
        eta_fwd * 100.0,
        del_rev * 1e15,
        net_rev * 1e15,
        eta_rev * 100.0
    );
    assert!(
        eta_rev >= min_eta,
        "{tag} reverse recovery {:.2}% < {:.2}%",
        eta_rev * 100.0,
        min_eta * 100.0
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn live_ngspice_gf180_swap_scratch_3cnot_8of8_rot_toffoli4_and_adder2() {
    let tools = locate_live_tools()
        .expect("live ngspice 45.2 and pinned GF180MCU PDK required for --ignored test");
    let dir = make_temp_dir("gf180");

    let swap_rev = RevCircuit::from_gates(
        vec!["a".into(), "b".into()],
        1,
        vec![],
        0,
        vec![RevGate::Swap { a: 0, b: 1 }],
    )
    .unwrap();
    let swap_net = lower_rev_circuit_r4lal(&swap_rev, "swap").unwrap();
    verify_fwd_rev_vector(&tools, &dir, &swap_net, "swap_10", &[1, 0], 0.90);

    let scr3_rev = RevCircuit::from_gates(
        vec!["a".into(), "b".into(), "c".into()],
        1,
        vec![],
        1,
        vec![
            RevGate::Cnot {
                control: 0,
                target: 3,
            },
            RevGate::Cnot {
                control: 3,
                target: 1,
            },
            RevGate::Cnot {
                control: 0,
                target: 3,
            },
        ],
    )
    .unwrap();
    let scr3_net = lower_rev_circuit_r4lal(&scr3_rev, "scr3cnot").unwrap();
    assert!(scr3_net.zero_garbage);
    assert_eq!(scr3_net.scratch_inputs.len(), 1);
    for pat in 0..8u32 {
        let vec = [pat & 1, (pat >> 1) & 1, (pat >> 2) & 1];
        verify_fwd_rev_vector(
            &tools,
            &dir,
            &scr3_net,
            &format!("scr3cnot_{pat}"),
            &vec,
            0.88,
        );
    }

    let (_, rot_toff) = lower_kernel_r4lal(&ROT_TOFFOLI4).unwrap();
    verify_fwd_rev_vector(
        &tools,
        &dir,
        &rot_toff,
        "rot_toffoli4",
        &[0b1011, 0b1101, 0b0110],
        0.85,
    );

    let (_, adder2) = lower_kernel_r4lal(&ADDER2).unwrap();
    verify_fwd_rev_vector(&tools, &dir, &adder2, "adder2_3_2", &[3, 2], 0.88);
}
