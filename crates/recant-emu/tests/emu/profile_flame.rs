//! Deterministic stack exports, including untrusted user-provided symbols.

use recant_emu::asm::assemble;
use recant_emu::profile::{ProcSpan, ProfileConfig};
use recant_emu::profile_arch::ArchKind;
use recant_emu::profile_stack::{
    StackProfile, profile_stack_program, profile_stack_program_round_trip,
};

use super::profile::JsonParser;
use super::profile_stack::{NEST, recursive};

fn report(src: &str) -> StackProfile {
    profile_stack_program(&assemble(src).unwrap(), &ProfileConfig::default()).report
}

fn named(label: &str) -> StackProfile {
    let cfg = ProfileConfig::default().with_proc_spans(vec![ProcSpan::new(label, 0, 2)]);
    profile_stack_program(&assemble("ADDI r1, 1\nHALT").unwrap(), &cfg).report
}

#[test]
fn folded_self_work_is_sorted_and_exact() {
    let p = report(NEST);
    assert_eq!(p.to_folded_steps(), "main 5\nmain;f 13\nmain;f;g 5\n");
    assert_eq!(p.to_folded_steps(), p.to_folded_arch_cost(ArchKind::PisaT));
    for arch in ArchKind::ALL {
        let folded = p.to_folded_arch_cost(arch);
        let mut keys = Vec::new();
        let mut total = 0u64;
        for line in folded.lines() {
            let (path, weight) = line.rsplit_once(' ').unwrap();
            keys.push(path);
            total += weight.parse::<u64>().unwrap();
        }
        assert_eq!(keys, ["main", "main;f", "main;f;g"]);
        assert_eq!(total as f64, p.arch_cost(arch).total_cost);
    }
    assert_eq!(
        named("one;two\nthree\r\0").to_folded_steps(),
        "one_two_three__ 1\n"
    );
    let nested = assemble(NEST).unwrap();
    let cfg = ProfileConfig::default().with_proc_spans(vec![
        ProcSpan::new("z", 0, 5),
        ProcSpan::new("b", 5, 17),
        ProcSpan::new("a", 17, 22),
    ]);
    assert_eq!(
        profile_stack_program(&nested, &cfg)
            .report
            .to_folded_steps(),
        "z 5\nz;b 13\nz;b;a 5\n"
    );
}

#[test]
fn json_and_markdown_keep_hostile_names_inside_cells() {
    let name = "x|\u{60}<&>\r\n\0\t\x1f\x7f[link](url)\\\"";
    let p = named(name);
    let json = p.to_json();
    JsonParser::parse_strict(&json).unwrap();
    assert_eq!(json, p.to_json());
    assert!(json.contains(r#"\r\n\u0000\t\u001f"#));
    assert!(json.contains(r#""dominant_class":"arith""#));
    assert!(json.contains(r#""optical_mzi":{"self_cost":8,"inclusive_cost":8}"#));
    let md = p.to_markdown();
    assert!(md.contains("x&#124;&#96;&lt;&amp;&gt;"));
    assert!(md.contains("&#91;link&#93;"));
    assert!(!md.chars().any(|c| c.is_control() && c != '\n'));
    assert_eq!(md.lines().filter(|s| s.starts_with("| x")).count(), 4);
    let p = profile_stack_program_round_trip(&assemble(NEST).unwrap(), &ProfileConfig::default());
    JsonParser::parse_strict(&p.to_json()).unwrap();
    assert!(p.to_markdown().contains("(PASS)"));
}

#[test]
fn svg_tooltips_escaped_text_and_proportional_widths() {
    let nested = report(NEST);
    let svg = nested.to_flamegraph_svg(ArchKind::PisaT);
    assert_eq!(svg, nested.to_flamegraph_svg(ArchKind::PisaT));
    assert_eq!(svg.matches("<rect ").count(), 3);
    assert_eq!(svg.matches("<title>").count(), 3);
    assert!(svg.contains(
        "stack_path=main;f;g | inclusive_steps=5 | self_steps=5 | 21.74% of total steps"
    ));
    assert!(svg.contains(r#"<rect x="16.000" y="110" width="1168.000000""#));
    assert!(svg.contains(r#"<rect x="16.000" y="62" width="253.913043""#));
    for arch in ArchKind::ALL {
        assert_eq!(svg.matches(&format!(" | {}=", arch.name())).count(), 3);
    }
    let hostile = named("<script>alert(\"'&\")</script>\u{ffff}\u{fffe}\0\x08\r\n");
    let svg = hostile.to_flamegraph_svg(ArchKind::OpticalMzi);
    assert!(!svg.contains("<script"));
    assert!(!svg.contains(['\0', '\x08', '\r', '\u{ffff}', '\u{fffe}']));
    assert!(svg.contains("&lt;script&gt;alert(&quot;&apos;&amp;&quot;)&lt;/script&gt;"));
    let long = named(&"µ".repeat(300)).to_flamegraph_svg(ArchKind::PisaT);
    assert!(long.contains("…</text>"));
}

#[test]
fn empty_zero_cost_and_deep_narrow_svg_frames() {
    let empty = report("HALT");
    let swap = report("SWAP r1, r2\nHALT");
    for p in [&empty, &swap] {
        let json = p.to_json();
        JsonParser::parse_strict(&json).unwrap();
        assert!(!json.contains("NaN") && !json.contains("Infinity"));
        let svg = p.to_flamegraph_svg(ArchKind::OpticalMzi);
        assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg""#));
        assert!(svg.ends_with("</svg>\n"));
        assert!(!svg.contains("<rect"));
        assert!(p.to_folded_arch_cost(ArchKind::OpticalMzi).is_empty());
    }
    assert!(empty.to_folded_steps().is_empty());
    let deep = profile_stack_program(&recursive(260), &ProfileConfig::default()).report;
    let svg = deep.to_flamegraph_svg(ArchKind::PisaT);
    assert_eq!(svg.matches("<rect ").count(), 258);
    assert_eq!(svg.matches("<title>").count(), 258);
    assert!(svg.contains("&lt;truncated&gt;"));
    let narrowest = svg
        .lines()
        .find(|l| l.contains("&lt;truncated&gt;"))
        .unwrap();
    assert!(narrowest.contains("<rect ") && !narrowest.contains("<text "));
}
