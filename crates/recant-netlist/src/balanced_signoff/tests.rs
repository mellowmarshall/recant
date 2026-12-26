//! Representative vectors on every physical pipeline. The example runs
//! every vector through the same public signoff API and writes the files.

use super::*;
use crate::adiabatic::AdiabaticFamily;
use crate::adiabatic_lower::lower_kernel;
use crate::kernels::ADDER;
use PhysicalTarget::*;

const CFG: SpiceHarnessConfig = SpiceHarnessConfig {
    vdd_v: 1.0,
    freq_hz: 1e6,
    cycles: 2,
    t_step_s: 1e-9,
};

fn check_pair(name: &str, target: PhysicalTarget, count: usize) {
    let spec = PhysicalTargetSpec::new(target);
    let workloads::Workload {
        net,
        inputs: vectors,
        expected,
    } = workloads::lower(name, spec.family().unwrap()).unwrap();
    assert_eq!(vectors.len(), count);
    let inputs = [vectors[0].clone(), vectors[count - 1].clone()];
    let outputs = [expected[0].clone(), expected[count - 1].clone()];
    let (report, files) = run(name, &net, &spec, &inputs, CFG, Some(&outputs));
    assert_eq!(report.verdict, SignoffVerdict::Pass, "{name} {target:?}");
    assert_eq!(report.target, target);
    assert_eq!(report.vectors, 2);
    let source = if target == RtwoResonantMesh8Tap {
        "SIN"
    } else {
        "PWL"
    };
    assert!(
        report
            .to_json()
            .contains(&format!(r#""transient":{{"waveform":"{source}""#))
    );
    assert!(report.rail_energy_markdown("").is_err());
    let evidence = report.evidence.unwrap();
    let files = files.unwrap();
    let b = evidence.balance;
    assert!(b.skew_passed && b.functional_equivalence_verified);
    assert!(b.before.modulation_depth > b.after.modulation_depth);
    assert!(b.variance_reduction_pct > 0.0);
    assert_eq!(b.before.latency, net.terminal_stage());
    assert_eq!(
        b.after.buffers,
        b.before.buffers + b.added_alignment_buffers
    );
    assert_eq!(files.verilog.matches("    check_vector(").count(), 2);
    let cells = (2 * net.metrics.cell_count + b.added_alignment_buffers) as usize;
    assert_eq!(evidence.verilog.instances, cells);
    assert_eq!(evidence.spice.instances, cells);
    assert_eq!(files.verilog.lines().count(), evidence.verilog.lines);
    assert_eq!(files.spice.lines().count(), evidence.spice.lines);
    let buffers = b.before.buffers + b.after.buffers;
    assert_eq!(files.verilog.matches("_buf(s").count() as u64, buffers);
    assert_eq!(files.spice.matches("_buf\n").count() as u64, buffers + 1);
    let family = net.family.cell_prefix();
    let n = spec.phase_count;
    let depth = b.before.latency.max(b.after.latency);
    let cycles = (depth + n).div_ceil(n) + 1;
    assert_eq!(evidence.transient.cycles as usize, cycles);
    let stop = cycles as f64 * CFG.freq_hz.recip();
    assert!(files.spice.contains(&format!(".TRAN 1e-9 {stop:e} 0 1e-9")));
    for k in 0..n {
        assert_eq!(files.verilog.matches(&format!("input phi{k},")).count(), 2);
        assert_eq!(
            files
                .spice
                .matches(&format!(" phi{k} vdd vss {family}_"))
                .count(),
            files.verilog.matches(&format!(",phi{k},")).count()
        );
    }
    assert_eq!(files.spice.matches("\nVphi_").count(), 2 * n);
    assert_eq!(files.spice.matches("\n.MEASURE TRAN ").count(), 4 * n + 10);
    assert!(!files.verilog.contains(&format!("input phi{n},")));
}

#[test]
fn adder_on_all_clocks() {
    for target in [
        Adiabatic2Lal4Phase,
        AdiabaticS2Lal8Phase,
        RtwoResonantMesh8Tap,
    ] {
        check_pair("adder", target, 256);
    }
}

#[test]
fn complex_butterfly_on_all_clocks() {
    for target in [
        Adiabatic2Lal4Phase,
        AdiabaticS2Lal8Phase,
        RtwoResonantMesh8Tap,
    ] {
        check_pair("complex_butterfly", target, 32);
    }
}

#[test]
fn fir_on_all_clocks() {
    for target in [
        Adiabatic2Lal4Phase,
        AdiabaticS2Lal8Phase,
        RtwoResonantMesh8Tap,
    ] {
        check_pair("fir", target, 64);
    }
}

#[test]
fn fft8_q15_four_phase() {
    check_pair("fft8_q15", Adiabatic2Lal4Phase, 144);
}

#[test]
fn fft8_q15_eight_phase() {
    check_pair("fft8_q15", AdiabaticS2Lal8Phase, 144);
}

#[test]
fn fft8_q15_eight_tap() {
    check_pair("fft8_q15", RtwoResonantMesh8Tap, 144);
}

#[test]
fn digest_vectors_cover_padding_and_complete_blocks() {
    let artifact = ArtifactSummary::measure("hello", "h");
    assert_eq!(artifact.fnv1a, 0xa430d84680aabd0b);
    assert_eq!(
        artifact.sha256,
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    for (len, hash) in [
        (
            0,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            55,
            "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
        ),
        (
            56,
            "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a",
        ),
        (
            64,
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
        ),
    ] {
        assert_eq!(digest::sha256(&vec![b'a'; len]), hash);
    }
}

#[test]
fn failed_pairs_never_release_files() {
    let pack = balanced_signoff_pack(
        SpiceHarnessConfig {
            t_step_s: 0.0,
            ..CFG
        },
        |_, _| panic!("released a failed pair"),
    );
    assert_eq!(pack.comparisons.len(), 12);
    assert_eq!(pack.to_json().matches(r#""verdict":"Fail""#).count(), 12);
    for row in pack.comparisons {
        assert!(matches!(row.verdict,SignoffVerdict::Fail(ref reasons) if !reasons.is_empty()));
        assert!(row.evidence.is_none());
    }
    let (_, net) = lower_kernel(&ADDER, AdiabaticFamily::Lal2).unwrap();
    let spec = PhysicalTargetSpec::new(Adiabatic2Lal4Phase);
    for (s, vectors) in [
        (spec, vec![]),
        (spec, vec![vec![1, 16]]),
        (
            PhysicalTargetSpec {
                max_skew_s: 0.0,
                ..spec
            },
            vec![vec![0, 0]],
        ),
        (PhysicalTargetSpec::new(OpticalMziPassive), vec![vec![0, 0]]),
    ] {
        let (row, files) = build_balanced_signoff("adder", &net, &s, &vectors, CFG);
        assert!(matches!(row.verdict, SignoffVerdict::Fail(_)));
        assert!(files.is_none() && row.evidence.is_none());
    }
}

#[test]
fn strict_json_and_safe_markdown_cover_failures_and_nonfinite_data() {
    let (_, net) = lower_kernel(&ADDER, AdiabaticFamily::Lal2).unwrap();
    let spec = PhysicalTargetSpec::new(Adiabatic2Lal4Phase);
    let inputs = [vec![3, 5], vec![1, 15]];
    let controls: String = (0u8..=31).chain([127]).map(char::from).collect();
    let name = format!("λ|`&<>[]{}\"\\", controls);
    let (mut row, files) = build_balanced_signoff(&name, &net, &spec, &inputs, CFG);
    assert_eq!(
        (row.clone(), files),
        build_balanced_signoff(&name, &net, &spec, &inputs, CFG)
    );
    let e = row.evidence.as_mut().unwrap();
    e.transient.freq_hz = f64::NAN;
    e.balance.before.modulation_depth = f64::NAN;
    e.balance.after.capacitance_f[1] = f64::NEG_INFINITY;
    e.balance.variance_reduction_pct = f64::INFINITY;
    let failure = BalancedSignoff::failure("bad", spec.target, 0, name);
    let pack = BalancedSignoffPack {
        comparisons: vec![row, failure],
    };
    let json = pack.to_json();
    println!("ESCAPED {}", json.trim_end());
    assert_eq!(json, pack.to_json());
    assert_eq!(json.matches("null").count(), 5);
    assert_eq!(json.matches(r#"\u0000\u0001"#).count(), 2);
    assert_eq!(json.matches(r#"\b\t\n\u000b\f\r"#).count(), 2);
    assert!(!json.trim_end().chars().any(|c| c < ' '));
    assert!(json.ends_with("\"evidence\":null}]}\n"));
    let md = pack.to_markdown();
    assert_eq!(md, pack.to_markdown());
    assert_eq!(md.matches("λ&#124;&#96;&amp;&lt;&gt;&#91;&#93;").count(), 4);
    assert!(!md.contains(['`', '<', '>']));
    assert!(!md.chars().any(|c| c != '\n' && c.is_control()));
    for c in controls.chars() {
        assert_eq!(md.matches(&format!("&#{};", c as u32)).count(), 4);
    }
    for text in [&json, &md] {
        for bad in ["NaN", "Infinity", "inf"] {
            assert!(!text.contains(bad));
        }
    }
}
