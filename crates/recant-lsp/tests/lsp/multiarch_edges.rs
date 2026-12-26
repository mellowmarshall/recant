#![doc = "Edge-case, Edition 2027, monomorphization, and fail-closed LSP tests for multi-arch telemetry."]

use crate::json::{Json, number, object, string};
use crate::multiarch::{assert_four_archs_and_ranking, assert_provenance, error_code};
use crate::protocol::{Client, at, doc, field, file_uri, invalid, put};
use crate::protocol_navigation::hover_text;
use std::path::Path;

#[test]
fn unbounded_and_monomorphized_procedures_report_cleanly() {
    let ub_uri = "file:///multiarch/unbounded_burn.rc";
    let ub_src = "edition \"2026\"\nu32 k\nu32 b\nprocedure main\n  from b == 0 do burn b; b += 1; k += 0 loop skip until k == 1\n";
    let mono_uri = "file:///multiarch/mono.rc";
    let mono_src = "edition \"2027\"\na: u32\nb: u32\nfn bump(v: &mut u32) { v += 1 }\nfn main() { cant bump(&mut a); cant bump(&mut b) }\n";

    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    client.open(ub_uri, ub_src);
    assert!(client.published(ub_uri, Some(1)).is_empty());

    let ub_hover = client.result(
        "textDocument/hover",
        at(ub_uri, ub_src, ub_src.find("main").unwrap()),
    );
    let md = hover_text(&ub_hover);
    assert!(
        md.contains("Worst-case energy events: no inferred bound"),
        "{md}"
    );
    assert!(md.contains("Status: unbounded (`unbounded_loop`)"), "{md}");
    assert!(md.contains("Charge audit: `ChargeFault`"), "{md}");

    let ub_lenses = client.result("textDocument/codeLens", doc(ub_uri));
    let ub_lens = &ub_lenses.array().unwrap()[0];
    assert_eq!(
        field(field(ub_lens, "command"), "title").str(),
        Some("unbounded · ChargeFault · 0 callers")
    );
    let ub_data = field(ub_lens, "data");
    assert_eq!(field(ub_data, "bounded"), &Json::Bool(false));
    assert_eq!(
        field(ub_data, "charge_classification").str(),
        Some("ChargeFault")
    );
    assert_eq!(field(ub_data, "refusal_kind").str(), Some("unbounded_loop"));

    let ub_report = client.result("recant/archCostReport", doc(ub_uri));
    assert_eq!(field(&ub_report, "main_bounded"), &Json::Bool(false));
    assert_eq!(
        field(&ub_report, "charge_classification").str(),
        Some("ChargeFault")
    );
    assert!(
        field(&ub_report, "architectures")
            .array()
            .unwrap()
            .is_empty()
    );
    assert!(field(&ub_report, "ranking").array().unwrap().is_empty());
    let ub_proc = &field(&ub_report, "procedures").array().unwrap()[0];
    assert_eq!(field(ub_proc, "status").str(), Some("unbounded"));
    assert_eq!(
        field(field(ub_proc, "refusal"), "kind").str(),
        Some("unbounded_loop")
    );

    let ub_audit = client.result("recant/chargeAudit", doc(ub_uri));
    assert_eq!(
        field(&ub_audit, "classification").str(),
        Some("ChargeFault")
    );
    assert_eq!(field(&ub_audit, "sound"), &Json::Bool(false));
    assert_eq!(field(&ub_audit, "wf_ok"), &Json::Bool(true));
    assert_eq!(field(&ub_audit, "park_sound"), &Json::Bool(true));
    assert_eq!(field(&ub_audit, "involutive"), &Json::Bool(true));

    client.open(mono_uri, mono_src);
    assert!(client.published(mono_uri, Some(1)).is_empty());
    let bump_hover = client.result(
        "textDocument/hover",
        at(mono_uri, mono_src, mono_src.find("bump(").unwrap()),
    );
    let bump_md = hover_text(&bump_hover);
    assert!(bump_md.contains("across 2 specializations"), "{bump_md}");
    assert!(
        bump_md.contains("`optical-mzi` (Photonic MZI):"),
        "{bump_md}"
    );

    let mut params = doc(mono_uri);
    put(&mut params, "procedure", string("bump"));
    let mono_report = client.result("recant/archCostReport", params);
    let mono_procs = field(&mono_report, "procedures").array().unwrap();
    assert_eq!(mono_procs.len(), 2);
    for proc in mono_procs {
        assert_eq!(field(proc, "source_name").str(), Some("bump"));
    }
    assert_four_archs_and_ranking(&mono_report);

    let first_lowered = field(&mono_procs[0], "name").str().unwrap().to_owned();
    let mut single_params = doc(mono_uri);
    put(&mut single_params, "procedure", string(&first_lowered));
    let single_report = client.result("recant/archCostReport", single_params);
    assert_eq!(
        field(&single_report, "procedures").array().unwrap().len(),
        1
    );
    assert_four_archs_and_ranking(&single_report);

    client.close();
}

#[test]
fn ed2027_simd_fixed_law_fixture_telemetry_end_to_end() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/simd_fixed_law.rc")
        .canonicalize()
        .unwrap();
    let uri = file_uri(&path);
    let src = std::fs::read_to_string(&path).unwrap();

    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    client.open(&uri, &src);
    assert!(client.published(&uri, Some(1)).is_empty());

    let exercise_pos = src.find("fn exercise()").unwrap() + 3;
    let hover = client.result("textDocument/hover", at(&uri, &src, exercise_pos));
    let md = hover_text(&hover);
    assert!(md.contains("Worst-case energy events: data:"), "{md}");
    assert!(md.contains("`pisa-t` (PISA-T):"), "{md}");
    assert!(
        md.contains("`adiabatic-2lal` (Adiabatic 2LAL/S2LAL):"),
        "{md}"
    );
    assert!(md.contains("`optical-mzi` (Photonic MZI):"), "{md}");
    assert!(md.contains("`native-host` (Native Host):"), "{md}");
    assert!(md.contains("Charge audit: `ZeroBurn`"), "{md}");

    let report = client.result("recant/archCostReport", doc(&uri));
    assert_eq!(field(&report, "wf_valid"), &Json::Bool(true));
    assert_eq!(field(&report, "all_bounded"), &Json::Bool(true));
    assert_eq!(
        field(&report, "charge_classification").str(),
        Some("ZeroBurn")
    );
    assert_provenance(&report);
    assert_four_archs_and_ranking(&report);

    let mut filter = doc(&uri);
    put(&mut filter, "procedure", string("exercise"));
    let filtered = client.result("recant/archCostReport", filter);
    let filtered_procs = field(&filtered, "procedures").array().unwrap();
    assert_eq!(filtered_procs.len(), 1);
    assert_eq!(
        field(&filtered_procs[0], "source_name").str(),
        Some("exercise")
    );
    assert_four_archs_and_ranking(&filtered);

    let audit = client.result("recant/chargeAudit", doc(&uri));
    assert_eq!(field(&audit, "classification").str(), Some("ZeroBurn"));
    assert_eq!(field(&audit, "wf_ok"), &Json::Bool(true));
    assert_eq!(field(&audit, "park_sound"), &Json::Bool(true));
    assert_eq!(field(&audit, "involutive"), &Json::Bool(true));
    assert!(field(&audit, "burn_sites").array().unwrap().is_empty());

    client.close();
}

#[test]
fn fail_closed_error_paths_and_lifecycle_boundaries() {
    let ok_uri = "file:///multiarch/path%20with%20space/ok.rc";
    let ok_src = "edition \"2027\"\nx: u32\nfn main() { x += 1 }\n";
    let bad_uri = "file:///multiarch/syntax_err.rc";
    let bad_src = "edition \"2027\"\nfn main() { x += ";
    let park_uri = "file:///multiarch/park_err.rc";
    let park_src = "edition \"2026\"\nu32 x\nprocedure main\n  park x;\n  x += 1;\n  wake x\n";

    let mut client = Client::start();
    for method in ["recant/archCostReport", "recant/chargeAudit"] {
        let early = client.request(method, doc(ok_uri));
        assert_eq!(error_code(&early), Some(-32002), "{method}");
    }

    client.initialize();
    client.notify("initialized", object([]));

    for method in ["recant/archCostReport", "recant/chargeAudit"] {
        for params in [
            Json::Null,
            object([]),
            Json::Array(Vec::new()),
            string("bad"),
            number(42),
            object([("textDocument", Json::Null)]),
            object([("textDocument", object([]))]),
            object([("textDocument", object([("uri", string(""))]))]),
            object([("textDocument", object([("uri", string("not-a-uri"))]))]),
            object([("uri", string("file:///bad%xx"))]),
            object([
                ("textDocument", object([("uri", string(ok_uri))])),
                ("uri", string(bad_uri)),
            ]),
        ] {
            invalid(&client.request(method, params));
        }
        let missing = client.request(method, doc("file:///multiarch/not_open.rc"));
        assert_eq!(error_code(&missing), Some(-32001), "{method}");
    }

    client.open(ok_uri, ok_src);
    assert!(client.published(ok_uri, Some(1)).is_empty());
    for bad_proc in [
        string(""),
        number(7),
        Json::Bool(true),
        Json::Array(Vec::new()),
        object([]),
        string("does_not_exist"),
    ] {
        let mut params = doc(ok_uri);
        put(&mut params, "procedure", bad_proc);
        invalid(&client.request("recant/archCostReport", params));
    }

    client.open(bad_uri, bad_src);
    assert!(!client.published(bad_uri, Some(1)).is_empty());
    client.open(park_uri, park_src);
    assert!(!client.published(park_uri, Some(1)).is_empty());
    for method in ["recant/archCostReport", "recant/chargeAudit"] {
        for uri in [bad_uri, park_uri] {
            let err = client.request(method, doc(uri));
            assert_eq!(error_code(&err), Some(-32003), "{method} on {uri}");
        }
    }

    let ok_report = client.result("recant/archCostReport", doc(ok_uri));
    assert_eq!(field(&ok_report, "uri").str(), Some(ok_uri));
    assert_four_archs_and_ranking(&ok_report);

    client.result("shutdown", Json::Null);
    for method in ["recant/archCostReport", "recant/chargeAudit"] {
        let after = client.request(method, doc(ok_uri));
        assert_eq!(error_code(&after), Some(-32600), "{method}");
    }
    client.notify("exit", Json::Null);
    client.wait_exit(0);
}
