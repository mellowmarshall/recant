#![doc = "End-to-end LSP protocol tests for multi-architecture cost projections and charge-audit telemetry."]

use crate::json::{Json, object, string};
use crate::protocol::{Client, at, doc, field, put};
use crate::protocol_navigation::hover_text;
use std::collections::BTreeMap;

pub(crate) const ARCHS: [&str; 4] = ["pisa-t", "adiabatic-2lal", "optical-mzi", "native-host"];
const BREAKDOWN_KEYS: [&str; 8] = [
    "arithmetic",
    "xor_swap",
    "control",
    "memory",
    "call_uncall",
    "park_wake",
    "burn",
    "io",
];

pub(crate) fn error_code(response: &Json) -> Option<i32> {
    field(field(response, "error"), "code").integer()
}

fn arch_totals(report: &Json) -> BTreeMap<String, (u64, u64)> {
    field(report, "architectures")
        .array()
        .unwrap()
        .iter()
        .map(|entry| {
            let arch = field(entry, "arch").str().unwrap().to_owned();
            let total = field(entry, "total_cost").integer::<u64>().unwrap();
            let burn = field(entry, "burn_penalty").integer::<u64>().unwrap();
            (arch, (total, burn))
        })
        .collect()
}

pub(crate) fn assert_provenance(report: &Json) {
    let prov = field(report, "provenance");
    assert_eq!(field(prov, "kind").str(), Some("analytical_static_model"));
    assert_eq!(field(prov, "measured_hardware_energy"), &Json::Bool(false));
    let disclaimer = field(prov, "disclaimer").str().unwrap();
    assert!(disclaimer.contains("NOT measured"), "{disclaimer}");
}

pub(crate) fn assert_four_archs_and_ranking(report: &Json) {
    let archs = field(report, "architectures").array().unwrap();
    let names: Vec<_> = archs
        .iter()
        .map(|item| field(item, "arch").str().unwrap())
        .collect();
    assert_eq!(names, ARCHS);
    for item in archs {
        assert!(field(item, "label").str().is_some());
        let breakdown = field(item, "breakdown");
        for key in BREAKDOWN_KEYS {
            let bucket = field(breakdown, key);
            assert!(field(bucket, "count").integer::<u64>().is_some());
            assert!(field(bucket, "cost").integer::<u64>().is_some());
        }
        assert!(
            !field(field(item, "symbolic"), "terms")
                .array()
                .unwrap()
                .is_empty()
        );
    }
    let ranking = field(report, "ranking").array().unwrap();
    assert_eq!(ranking.len(), 4);
    let ranks: Vec<usize> = ranking
        .iter()
        .map(|entry| field(entry, "rank").integer().unwrap())
        .collect();
    assert_eq!(ranks, [1, 2, 3, 4]);
    let totals: Vec<u64> = ranking
        .iter()
        .map(|entry| field(entry, "total_cost").integer().unwrap())
        .collect();
    for pair in totals.windows(2) {
        assert!(pair[0] <= pair[1], "{totals:?}");
    }
}

#[test]
fn ed2026_zero_burn_hover_code_lens_cost_report_and_charge_audit() {
    let uri = "file:///multiarch/ed2026_zero_burn.rc";
    let src = "\
edition \"2026\"
u32 x
u32 y
u32 z
procedure mix
  x += 5;
  y ^= x;
  x <=> y
procedure main
  park z;
  call mix;
  wake z
";
    let mut client = Client::start();
    let init = client.initialize();
    client.notify("initialized", object([]));
    let exp = field(
        field(field(&init, "capabilities"), "experimental"),
        "recant",
    );
    assert_eq!(field(exp, "archCostReport"), &Json::Bool(true));
    assert_eq!(field(exp, "chargeAudit"), &Json::Bool(true));

    client.open(uri, src);
    assert!(client.published(uri, Some(1)).is_empty());

    let mix_pos = src.find("procedure mix").unwrap() + "procedure ".len();
    let mix_hover = client.result("textDocument/hover", at(uri, src, mix_pos));
    let md = hover_text(&mix_hover);
    assert!(md.contains("Worst-case energy events: data:"), "{md}");
    for needle in [
        "analytical static model; not measured hardware energy",
        "`pisa-t` (PISA-T):",
        "`adiabatic-2lal` (Adiabatic 2LAL/S2LAL):",
        "`optical-mzi` (Photonic MZI):",
        "`native-host` (Native Host):",
        "Ranking (lowest model cost):",
        "Charge audit: `ZeroBurn`",
        "wf: ok, park: ok, involutive: ok",
    ] {
        assert!(md.contains(needle), "missing {needle:?} in:\n{md}");
    }

    let lenses = client.result("textDocument/codeLens", doc(uri));
    let lens_items = lenses.array().unwrap();
    assert_eq!(lens_items.len(), 2);
    for lens in lens_items {
        let title = field(field(lens, "command"), "title").str().unwrap();
        assert!(title.starts_with("0 erased bits · "), "{title}");
        let data = field(lens, "data");
        assert_eq!(
            field(data, "schema").str(),
            Some("recant.lsp.code_lens_telemetry.v1")
        );
        assert_eq!(field(data, "bounded"), &Json::Bool(true));
        assert_eq!(field(data, "charge_classification").str(), Some("ZeroBurn"));
        assert!(ARCHS.contains(&field(data, "best_arch").str().unwrap()));
        assert!(field(data, "best_total_cost").integer::<u64>().is_some());
        let projs = field(data, "projections");
        for arch in ARCHS {
            assert!(field(projs, arch).integer::<u64>().is_some(), "{arch}");
        }
        assert_eq!(
            field(field(data, "provenance"), "measured_hardware_energy"),
            &Json::Bool(false)
        );
    }

    let report = client.result("recant/archCostReport", doc(uri));
    let report_uri = client.result("recant/archCostReport", object([("uri", string(uri))]));
    assert_eq!(report, report_uri);
    assert_eq!(
        field(&report, "schema").str(),
        Some("recant.lsp.arch_cost_report.v1")
    );
    assert_eq!(field(&report, "uri").str(), Some(uri));
    assert_eq!(field(&report, "procedure"), &Json::Null);
    assert_eq!(field(&report, "wf_valid"), &Json::Bool(true));
    assert_eq!(field(&report, "main_bounded"), &Json::Bool(true));
    assert_eq!(field(&report, "all_bounded"), &Json::Bool(true));
    assert_eq!(
        field(&report, "charge_classification").str(),
        Some("ZeroBurn")
    );
    assert_provenance(&report);
    assert_four_archs_and_ranking(&report);
    let procs = field(&report, "procedures").array().unwrap();
    assert_eq!(procs.len(), 2);
    assert_eq!(field(&procs[0], "name").str(), Some("main"));
    assert_eq!(field(&procs[1], "name").str(), Some("mix"));

    let mut filtered_params = doc(uri);
    put(&mut filtered_params, "procedure", string("mix"));
    let filtered = client.result("recant/archCostReport", filtered_params);
    assert_eq!(field(&filtered, "procedure").str(), Some("mix"));
    let filtered_procs = field(&filtered, "procedures").array().unwrap();
    assert_eq!(filtered_procs.len(), 1);
    assert_eq!(field(&filtered_procs[0], "name").str(), Some("mix"));
    assert_four_archs_and_ranking(&filtered);

    let audit = client.result("recant/chargeAudit", doc(uri));
    let audit_uri = client.result("recant/chargeAudit", object([("uri", string(uri))]));
    assert_eq!(audit, audit_uri);
    assert_eq!(
        field(&audit, "schema").str(),
        Some("recant.lsp.charge_audit.v1")
    );
    assert_eq!(field(&audit, "uri").str(), Some(uri));
    assert_eq!(field(&audit, "classification").str(), Some("ZeroBurn"));
    assert_eq!(field(&audit, "sound"), &Json::Bool(true));
    assert_eq!(field(&audit, "wf_ok"), &Json::Bool(true));
    assert_eq!(field(&audit, "park_sound"), &Json::Bool(true));
    assert_eq!(field(&audit, "involutive"), &Json::Bool(true));
    assert!(field(&audit, "burn_sites").array().unwrap().is_empty());
    let park_sites = field(&audit, "park_sites").array().unwrap();
    let wake_sites = field(&audit, "wake_sites").array().unwrap();
    assert_eq!(park_sites.len(), 1);
    assert_eq!(wake_sites.len(), 1);
    assert_eq!(field(&park_sites[0], "kind").str(), Some("park"));
    assert_eq!(field(&park_sites[0], "var_name").str(), Some("z"));
    assert_eq!(field(&wake_sites[0], "kind").str(), Some("wake"));
    assert_eq!(field(&wake_sites[0], "var_name").str(), Some("z"));
    let counts = field(&audit, "counts");
    assert_eq!(field(counts, "burn_sites").integer::<usize>(), Some(0));
    assert_eq!(field(counts, "park_sites").integer::<usize>(), Some(1));
    assert_eq!(field(counts, "wake_sites").integer::<usize>(), Some(1));
    assert_eq!(field(counts, "total_sites").integer::<usize>(), Some(2));
    assert_eq!(
        field(field(&audit, "op_ratios"), "reversible_to_burn_ratio"),
        &Json::Null
    );
    let audit_procs = field(&audit, "procedures").array().unwrap();
    assert_eq!(audit_procs.len(), 2);
    assert_eq!(field(&audit_procs[0], "sites").array().unwrap().len(), 2);
    assert_eq!(field(&audit_procs[1], "sites").array().unwrap().len(), 0);

    client.close();
}

#[test]
fn bounded_burn_procedure_reports_bounded_burn_and_cost_bump_across_all_targets() {
    let base_uri = "file:///multiarch/base.rc";
    let burn_uri = "file:///multiarch/burn.rc";
    let base_src = "edition \"2027\"\nx: u32\nfn main() { x += 1 }\n";
    let burn_src = "edition \"2027\"\nx: u32\nfn main() { x += 1; burn x }\n";

    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    client.open(base_uri, base_src);
    assert!(client.published(base_uri, Some(1)).is_empty());
    client.open(burn_uri, burn_src);
    assert!(client.published(burn_uri, Some(1)).is_empty());

    let base_report = client.result("recant/archCostReport", doc(base_uri));
    let burn_report = client.result("recant/archCostReport", doc(burn_uri));
    assert_eq!(
        field(&base_report, "charge_classification").str(),
        Some("ZeroBurn")
    );
    assert_eq!(
        field(&burn_report, "charge_classification").str(),
        Some("BoundedBurn")
    );
    assert_four_archs_and_ranking(&burn_report);

    let base_costs = arch_totals(&base_report);
    let burn_costs = arch_totals(&burn_report);
    for arch in ARCHS {
        let (base_total, base_burn) = base_costs[arch];
        let (burn_total, burn_pen) = burn_costs[arch];
        assert_eq!(base_burn, 0, "{arch}");
        assert!(burn_pen > 0, "{arch}: burn_penalty={burn_pen}");
        assert!(
            burn_total > base_total,
            "{arch}: burn={burn_total} <= base={base_total}"
        );
    }

    let burn_hover = client.result(
        "textDocument/hover",
        at(burn_uri, burn_src, burn_src.find("main").unwrap()),
    );
    let md = hover_text(&burn_hover);
    assert!(md.contains("Charge audit: `BoundedBurn`"), "{md}");
    assert!(md.contains("proc burn ops: 1, worst burn words: 1"), "{md}");

    let lenses = client.result("textDocument/codeLens", doc(burn_uri));
    let lens = &lenses.array().unwrap()[0];
    assert_eq!(
        field(field(lens, "command"), "title").str(),
        Some("32 erased bits · 1 data · 0 callers")
    );
    assert_eq!(
        field(field(lens, "data"), "charge_classification").str(),
        Some("BoundedBurn")
    );

    let audit = client.result("recant/chargeAudit", doc(burn_uri));
    assert_eq!(field(&audit, "classification").str(), Some("BoundedBurn"));
    assert_eq!(field(&audit, "sound"), &Json::Bool(true));
    assert_eq!(field(&audit, "wf_ok"), &Json::Bool(true));
    assert_eq!(field(&audit, "park_sound"), &Json::Bool(true));
    assert_eq!(field(&audit, "involutive"), &Json::Bool(true));
    let burn_sites = field(&audit, "burn_sites").array().unwrap();
    assert_eq!(burn_sites.len(), 1);
    assert_eq!(field(&burn_sites[0], "kind").str(), Some("burn"));
    assert_eq!(field(&burn_sites[0], "var_name").str(), Some("x"));
    assert_eq!(
        field(field(&audit, "op_ratios"), "burn_ops").integer::<u64>(),
        Some(1)
    );
    assert_eq!(
        field(field(&audit, "op_ratios"), "erased_bits").integer::<u64>(),
        Some(32)
    );
    assert_eq!(
        field(field(&audit, "op_ratios"), "worst_case_burn_words").integer::<u64>(),
        Some(1)
    );
    client.close();
}
