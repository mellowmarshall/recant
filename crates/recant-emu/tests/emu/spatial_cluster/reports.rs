use super::*;
use recant_emu::profile::ProfileConfig;
use recant_emu::profile_arch::ArchKind;
use recant_emu::profile_stack::profile_stack_program;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn dynamic_opcode_costs_match_the_stack_profiler() {
    let body = include_str!("../../../programs/ex_nest.s");
    let profile = profile_stack_program(&assemble(body).unwrap(), &ProfileConfig::default()).report;
    for (arch, model) in [
        (ProfileArch::Pisa, ArchKind::PisaT),
        (ProfileArch::TwoLal, ArchKind::Adiabatic2Lal),
        (ProfileArch::S2Lal, ArchKind::Adiabatic2Lal),
        (ProfileArch::Rtwo, ArchKind::Rtwo8Phase),
        (ProfileArch::Optical, ArchKind::OpticalMzi),
    ] {
        let mut spec = pair(vec![], vec![]);
        spec.islands[0] = island(A, body, vec![RunPisa { steps: 7 }, RunUntilHalt]);
        spec.islands[0].arch = arch;
        let run = exec_forward(&spec, RR).unwrap();
        let row = &run.profile().islands[&A];
        assert_eq!(
            row.compute_cost,
            model.cost(&profile.root().inclusive_opcodes)
        );
        assert_eq!(row.steps, profile.total_steps);
        assert_eq!(row.finish_ps, 230);
        let folded = run.profile().to_folded();
        for name in [
            "proc:f;compute;EXCH",
            "proc:g;compute;ADD",
            "compute;SWAPBR",
        ] {
            assert!(folded.contains(name));
        }
    }
}

#[test]
fn every_boundary_is_charged_at_the_executing_endpoint() {
    use ClusterLinkKind::*;
    use ProfileArch::*;
    let mut spec = pair(vec![send(1)], vec![recv(2)]);
    let mut totals = Vec::new();
    for (kind, cost) in [
        (SyncWire, 4),
        (HybridBond, 2),
        (SerDes, 250),
        (OpticalWdm, 10),
    ] {
        spec.channels[0].link = kind;
        for (src, dst) in [
            (Pisa, Pisa),
            (Optical, Pisa),
            (Pisa, Optical),
            (Optical, Optical),
        ] {
            spec.islands[0].arch = src;
            spec.islands[1].arch = dst;
            let run = exec_forward(&spec, RR).unwrap();
            let link = &run.profile().links[&AB];
            let optical = u64::from(src == Optical) + u64::from(dst == Optical);
            let conversions = if kind == OpticalWdm {
                2 - optical
            } else {
                optical
            };
            assert_eq!(link.conversions, conversions);
            assert_eq!(link.transfer_cost, cost);
            assert_eq!(link.eoe_cost, 20 * u128::from(conversions));
            assert_eq!(run.profile().total_cost(), cost + link.eoe_cost);
            if optical == 2 {
                totals.push(run.profile().total_cost());
            }
        }
    }
    assert!(totals[1] > totals[3]);
    spec.islands[1].actions.clear();
    spec.islands[0].arch = Pisa;
    let run = exec_forward(&spec, RR).unwrap();
    let link = &run.profile().links[&AB];
    assert_eq!(
        (link.transfer_cost, link.eoe_cost, link.conversions),
        (5, 20, 1)
    );
}

#[test]
fn spatial_cost_conservation_and_policy_independent_exports() {
    let spec = networks::pipeline();
    let reference = exec_forward(&spec, RR).unwrap();
    let profile = reference.profile();
    let folded = profile.to_folded();
    let svg = profile.to_flamegraph_svg();
    assert!(folded.contains("island:rotate(optical);channel:deltas(serdes);eoe 20\n"));
    assert!(folded.contains("island:mix(s2lal);compute;ADDI 12\n"));
    assert!(folded.contains("island:history(rtwo);channel:mixed(hybrid_bond);recv 4\n"));
    assert!(svg.contains("stack_path=island:source(2lal);proc:g;compute;ADD"));
    let mut sum = 0u128;
    let mut last = "";
    for line in folded.lines() {
        let (path, value) = line.rsplit_once(' ').unwrap();
        assert!(last < path);
        last = path;
        sum += value.parse::<u128>().unwrap();
    }
    assert_eq!(sum, 603);
    assert_eq!(sum, profile.total_cost());
    let compute: u128 = profile.islands.values().map(|i| i.compute_cost).sum();
    let transport: u128 = profile
        .links
        .values()
        .map(|l| l.transfer_cost + l.eoe_cost)
        .sum();
    assert_eq!((compute, transport), (275, 328));
    assert_eq!(sum, compute + transport);
    assert_eq!(
        transport,
        profile.islands.values().map(|i| i.channel_cost).sum()
    );
    for policy in SchedulePolicy::ALL {
        let run = exec_forward(&spec, policy).unwrap();
        assert_eq!(run.profile().to_json(), profile.to_json());
        assert_eq!(run.profile().to_markdown(), profile.to_markdown());
        assert_eq!(run.profile().to_folded(), folded);
        assert_eq!(run.profile().to_flamegraph_svg(), svg);
    }
}

#[test]
fn strict_json_and_standalone_xml_with_hostile_labels() {
    let mut spec = pair(vec![send(1)], vec![recv(2)]);
    spec.islands[0].name = "<script>\"'&</script>|;\n\u{0}\\\u{ffff}".into();
    spec.channels[0].name = "a|b[]!\t\r\u{1f}\u{fffe}".into();
    let run = exec_forward(&spec, RR).unwrap();
    let profile = run.profile();
    let json = profile.to_json();
    let md = profile.to_markdown();
    let svg = profile.to_flamegraph_svg();
    let folded = profile.to_folded();
    for report in [&json, &md, &svg] {
        assert!(report.contains("[I] UNCALIBRATED"));
    }
    assert!(md.contains("&lt;script&gt;"));
    assert!(md.contains("a&#124;b&#91;&#93;&#33;"));
    assert!(!md.chars().any(|c| c.is_control() && c != '\n'));
    assert_eq!(folded.lines().count(), 2);
    assert!(folded.lines().all(|line| line.matches(';').count() == 2));
    assert!(svg.contains("&lt;script&gt;&quot;&apos;&amp;&lt;/script&gt;"));
    assert!(!svg.contains("<script"));
    assert!(!json.contains("-0.0"));
    let script = r#"
import json, sys, xml.etree.ElementTree as ET
def unique(pairs):
    assert len(dict(pairs)) == len(pairs)
    return dict(pairs)
def reject(value):
    raise ValueError(value)
raw, xml = sys.stdin.buffer.read().split(b'\0')
report = json.loads(raw, object_pairs_hook=unique, parse_constant=reject)
json.dumps(report, allow_nan=False)
assert report['islands'][0]['name'].endswith('|;\n\0\\\uffff')
assert report['links'][0]['name'] == 'a|b[]!\t\r\x1f\ufffe'
assert sum(x['cost'] for x in report['leaves']) == report['total_cost'] == 4
root = ET.fromstring(xml)
ns = '{http://www.w3.org/2000/svg}'
assert root.tag == ns + 'svg'
assert len(list(root.iter(ns + 'rect'))) == 6
for node in root.iter():
    assert node.tag in {ns + tag for tag in ('svg','g','title','text','rect')}
    assert not any('href' in key or key.startswith('on') or 'url(' in val
                   for key, val in node.attrib.items())
"#;
    let mut child = Command::new("python3")
        .args(["-I", "-c", script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{json}\0{svg}").as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn zero_cost_instructions_remain_visible_in_json() {
    let mut spec = pair(vec![], vec![]);
    spec.islands[0] = island(A, "SWAP r1, r2\nHALT", vec![RunUntilHalt]);
    spec.islands[0].arch = ProfileArch::Optical;
    let run = exec_forward(&spec, RR).unwrap();
    let profile = run.profile();
    assert_eq!((profile.total_steps(), profile.total_cost()), (1, 0));
    assert!(profile.to_folded().is_empty());
    assert!(profile.to_flamegraph_svg().contains("No active cost"));
    assert!(profile.to_json().contains(r#""SWAP"],"count":1,"cost":0"#));
}
