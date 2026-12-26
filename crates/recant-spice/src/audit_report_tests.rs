#![doc = "Tier 1 tests for canonical RFC 8259 JSON and Markdown SPICE audit signoff reports."]

use std::io::Write as _;
use std::process::{Command, Stdio};

use super::*;
use crate::asap7::Flavor;
use crate::audit::{AuditConfig, BalancePolicy, audit_netlist, audit_spice};
use crate::audit_hier::{HierConfig, audit_hierarchical};
use crate::devices::{Device, Pair};
use crate::lal2::Family;
use crate::s2lal::Cell;
use crate::s2lal_gates::Netlist;

fn asap7_pair(flavor: Flavor) -> Pair {
    let (nm, pm) = flavor.models();
    Pair {
        nmos: Device {
            model: nm,
            l: 20e-9,
            nfin: 1,
        },
        pmos: Device {
            model: pm,
            l: 20e-9,
            nfin: 1,
        },
    }
}

fn validate_strict_rfc8259_json(json: &str, check_script: &str) {
    let mut child = Command::new("python3")
        .args(["-I", "-c", check_script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn python3 -I for RFC 8259 JSON check");
    child
        .stdin
        .take()
        .expect("child stdin")
        .write_all(json.as_bytes())
        .expect("write json to stdin");
    let out = child.wait_with_output().expect("wait for python3 -I");
    assert!(
        out.status.success(),
        "RFC 8259 validation failed:\nstdout: {}\nstderr: {}\njson:\n{json}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn json_escaping_and_finite_float_guards_obey_rfc8259() {
    let raw = "a\"b\\c\nline\t\r\u{0008}\u{000C}\u{0000}\u{001f}μm°C";
    let esc = escape_json_str(raw);
    assert_eq!(esc, "\"a\\\"b\\\\c\\nline\\t\\r\\b\\f\\u0000\\u001fμm°C\"");

    assert_eq!(format_json_f64(f64::NAN), "null");
    assert_eq!(format_json_f64(f64::INFINITY), "null");
    assert_eq!(format_json_f64(f64::NEG_INFINITY), "null");
    assert_eq!(format_json_f64(-0.0), "0.0");
    assert_eq!(format_json_f64(0.0), "0.0");
    assert_eq!(format_json_f64(3.0), "3.0");
    assert_eq!(format_json_f64(1.25), "1.25");

    let payload = format!(
        "{{\"s\":{esc},\"nan\":{},\"inf\":{},\"ninf\":{},\"neg0\":{},\"ok\":{},\"small\":{}}}",
        format_json_f64(f64::NAN),
        format_json_f64(f64::INFINITY),
        format_json_f64(f64::NEG_INFINITY),
        format_json_f64(-0.0),
        format_json_f64(3.0),
        format_json_f64(1.5e-12)
    );
    validate_strict_rfc8259_json(
        &payload,
        "import json, sys\n\
         def reject(tok): raise ValueError(f'non-RFC8259 constant: {tok}')\n\
         obj = json.loads(sys.stdin.read(), parse_constant=reject)\n\
         assert obj['s'] == 'a\"b\\\\c\\nline\\t\\r\\b\\f\\x00\\x1fμm°C'\n\
         assert obj['nan'] is None and obj['inf'] is None and obj['ninf'] is None\n\
         assert obj['neg0'] == 0.0 and obj['ok'] == 3.0\n\
         assert abs(obj['small'] - 1.5e-12) < 1e-24\n",
    );
}

#[test]
fn flat_report_json_and_markdown_are_valid_and_deterministic() {
    let pair = asap7_pair(Flavor::Sram);
    let mut net = Netlist::new(&pair, false).of_family(Family::S2lal);
    Cell::Buffer.build(&mut net);
    let clean = audit_netlist(&net, &AuditConfig::asap7_s2lal());
    assert!(clean.is_clean());

    let j1 = clean.to_json();
    let j2 = flat_to_json(&clean);
    assert_eq!(j1, j2);
    validate_strict_rfc8259_json(
        &j1,
        "import json, sys\n\
         def reject(tok): raise ValueError(tok)\n\
         doc = json.loads(sys.stdin.read(), parse_constant=reject)\n\
         assert doc['schema_version'] == 1\n\
         assert doc['kind'] == 'flat'\n\
         assert doc['status'] == 'PASS' and doc['clean'] is True\n\
         assert doc['summary']['transistor_count'] == 12\n\
         assert doc['summary']['nmos_count'] == 6 and doc['summary']['pmos_count'] == 6\n\
         assert doc['summary']['nmos_pmos_ratio'] == 1.0\n\
         assert doc['summary']['violation_count'] == 0\n\
         assert doc['violation_breakdown'] == [] and doc['violations'] == []\n\
         assert len(doc['dual_rail']) == 1 and doc['dual_rail'][0]['quad_balanced'] is True\n",
    );

    let md1 = clean.to_markdown();
    let md2 = flat_to_markdown(&clean);
    assert_eq!(md1, md2);
    assert!(md1.contains("# SPICE Structural Audit Signoff (PASS)"));
    assert!(md1.contains("| Status | PASS |"));
    assert!(md1.contains("No structural violations detected."));
    assert!(md1.contains("## Dual-Rail N/P Balance"));
    assert!(md1.contains("| `q` | 6 (3N/3P) | 6 (3N/3P) | 6 | 6 | yes |"));

    let nmos_only = "\
.subckt nmos_pipe|a`b a0h q0h
M0 ph1 a0h q0h 0 nmos_sram L=20n nfin=1
M1 q0h cl1 0 0 nmos_sram L=20n nfin=1
Vshort ph1 ph5 0
.ends
";
    let mut cfg = AuditConfig::asap7_lal2();
    cfg.balance = BalancePolicy::Disabled;
    let broken = audit_spice(nmos_only, &cfg);
    assert!(!broken.is_clean());
    let bj = broken.to_json();
    assert!(!bj.contains("NaN") && !bj.contains("inf"));
    validate_strict_rfc8259_json(
        &bj,
        "import json, sys\n\
         def reject(tok): raise ValueError(tok)\n\
         doc = json.loads(sys.stdin.read(), parse_constant=reject)\n\
         assert doc['status'] == 'FAIL' and doc['clean'] is False\n\
         assert doc['summary']['pmos_count'] == 0\n\
         assert doc['summary']['nmos_pmos_ratio'] is None\n\
         assert doc['summary']['violation_count'] >= 1\n\
         assert any(v['kind'] == 'shorted_rails' and v['severity'] == 'critical' for v in doc['violations'])\n",
    );
    let bmd = broken.to_markdown();
    assert!(bmd.contains("# SPICE Structural Audit Signoff (FAIL)"));
    assert!(bmd.contains("| N/P Ratio | n/a |"));
    assert!(bmd.contains("nmos_pipe\\|a\\`b"));
    assert!(bmd.contains("| flat | `shorted_rails` | critical |"));
}

#[test]
fn hierarchical_report_json_and_markdown_cover_pass_and_fail_paths() {
    let pair = asap7_pair(Flavor::Lvt);
    let mut buf_net = Netlist::new(&pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut buf_net);
    let clean_hier_deck = format!(
        ".SUBCKT lal2_buf a0h a1h q0h q1h\n{}.ENDS lal2_buf\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h m0h m1h lal2_buf\n\
         X2 m0h m1h q0h q1h lal2_buf\n\
         .ENDS top\n",
        buf_net.text()
    );
    let h_clean = audit_hierarchical(&clean_hier_deck, &HierConfig::asap7_lal2());
    assert!(h_clean.is_clean());
    let hj1 = h_clean.to_json();
    let hj2 = hier_to_json(&h_clean);
    assert_eq!(hj1, hj2);
    validate_strict_rfc8259_json(
        &hj1,
        "import json, sys\n\
         def reject(tok): raise ValueError(tok)\n\
         doc = json.loads(sys.stdin.read(), parse_constant=reject)\n\
         assert doc['kind'] == 'hierarchical'\n\
         assert doc['status'] == 'PASS' and doc['clean'] is True\n\
         assert doc['hierarchy']['root'] == 'top'\n\
         assert doc['hierarchy']['defined_subcircuits'] == 2\n\
         assert doc['hierarchy']['expanded_instances'] == 2\n\
         assert doc['hierarchy']['max_depth_reached'] == 1\n\
         assert doc['hierarchy']['flattened_transistors'] == 16\n\
         assert doc['hierarchy']['aborted_by_limit'] is False\n\
         assert doc['hierarchy_violations'] == [] and doc['violations'] == []\n",
    );
    let hmd1 = h_clean.to_markdown();
    let hmd2 = hier_to_markdown(&h_clean);
    assert_eq!(hmd1, hmd2);
    assert!(hmd1.contains("# Hierarchical SPICE Audit Signoff (PASS)"));
    assert!(hmd1.contains("## Hierarchy Stats"));
    assert!(hmd1.contains("| Expanded `X` Instances | 2 |"));
    assert!(hmd1.contains("| Flattened Transistors | 16 |"));

    let broken_hier = format!(
        ".SUBCKT lal2_buf a0h a1h q0h q1h\n{}\
         Mbad q0h a0h q0h 0 nmos_lvt L=20n nfin=1\n\
         .ENDS lal2_buf\n\
         .SUBCKT rec x0h x1h\n\
         Xloop x0h x1h rec\n\
         .ENDS rec\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         Xgood a0h a1h m0h m1h lal2_buf\n\
         xgood a0h a1h m0h m1h lal2_buf\n\
         Xarity m0h m1h q0h lal2_buf\n\
         Xcyc a0h a1h rec\n\
         .ENDS top\n",
        buf_net.text()
    );
    let h_fail = audit_hierarchical(&broken_hier, &HierConfig::asap7_lal2());
    assert!(!h_fail.is_clean());
    let fjson = h_fail.to_json();
    validate_strict_rfc8259_json(
        &fjson,
        "import json, sys\n\
         def reject(tok): raise ValueError(tok)\n\
         doc = json.loads(sys.stdin.read(), parse_constant=reject)\n\
         assert doc['status'] == 'FAIL' and doc['clean'] is False\n\
         hkinds = {v['kind'] for v in doc['hierarchy_violations']}\n\
         assert 'port_arity_mismatch' in hkinds and 'recursion_cycle' in hkinds\n\
         assert 'duplicate_instance' in hkinds\n\
         fkinds = {v['kind'] for v in doc['violations']}\n\
         assert 'degenerate_transistor' in fkinds\n\
         bkinds = {(b['scope'], b['kind']) for b in doc['violation_breakdown']}\n\
         assert ('hierarchy', 'recursion_cycle') in bkinds\n\
         assert ('hierarchy', 'duplicate_instance') in bkinds\n\
         assert ('flat', 'degenerate_transistor') in bkinds\n",
    );
    let fmd = h_fail.to_markdown();
    assert!(fmd.contains("# Hierarchical SPICE Audit Signoff (FAIL)"));
    assert!(fmd.contains("| hierarchy | `recursion_cycle` | critical |"));
    assert!(fmd.contains("| hierarchy | `duplicate_instance` | error |"));
    assert!(fmd.contains("| hierarchy | `port_arity_mismatch` | error |"));
    assert!(fmd.contains("| flat | `degenerate_transistor` | error |"));
}
