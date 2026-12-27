#[path = "../../../recant-syntax/tests/support/json.rs"]
#[allow(dead_code)]
mod json;

use json::Value;
use recant_core_model::spatial_cluster_energy::*;

#[test]
fn scorecards_round_trip_names_and_repeat_exactly() {
    let report = canonical_report().unwrap();
    let again = canonical_report().unwrap();
    let (encoded, markdown) = (report.to_json(), report.to_markdown());
    assert_eq!(encoded, again.to_json());
    assert_eq!(markdown, again.to_markdown());
    for text in [&encoded, &markdown] {
        assert!(text.contains("[S] CALIBRATED 10 MHz"));
        assert!(text.contains("[I] UNCALIBRATED"));
    }
    let Value::Obj(doc) = json::parse(&encoded).unwrap() else {
        panic!()
    };
    assert_eq!(doc["edition"], Value::Str("2028".to_owned()));
    let Value::Arr(rows) = &doc["clusters"] else {
        panic!()
    };
    assert_eq!(rows.len(), 10);
    for (i, item) in rows.iter().enumerate() {
        let Value::Obj(row) = item else { panic!() };
        let family = if i % 2 == 0 { "2LAL" } else { "S2LAL" };
        assert_eq!(row["family"], Value::Str(family.into()));
        assert_eq!(row["outputs_equal"], Value::Bool(true));
        assert_eq!(row["register_residue"], Value::Num(0.0));
        assert_eq!(row["slot_residue"], Value::Num(0.0));
        assert_eq!(row["policy_pairs"], Value::Num(16.0));
        let horizon = i >= 8;
        assert_eq!(
            row["inverse_refused_channel"],
            if horizon {
                Value::Num(12.0)
            } else {
                Value::Null
            }
        );
        let Value::Arr(legs) = &row["legs"] else {
            panic!()
        };
        assert_eq!(legs.len(), if horizon { 3 } else { 2 });
        for leg in legs {
            let Value::Obj(leg) = leg else { panic!() };
            for key in ["synchronous", "optimized"] {
                let Value::Obj(score) = &leg[key] else {
                    panic!()
                };
                let Value::Arr(loads) = &score["phase_aj"] else {
                    panic!()
                };
                let sum = loads
                    .iter()
                    .map(|x| match x {
                        Value::Num(v) => *v,
                        _ => panic!(),
                    })
                    .sum::<f64>();
                assert_eq!(leg["total_aj"], Value::Num(sum));
                let Value::Num(papr) = score["papr"] else {
                    panic!()
                };
                assert!(markdown.contains(&papr.to_string()));
            }
        }
    }
    let label = "a|b\n\r\t\"\\<tag>&\u{0000}\u{2028}⏱";
    let row = Comparison::run(label, &canonical_cases()[0].1, 8, 100).unwrap();
    let special = Scorecard::new(vec![row]).unwrap();
    let Value::Obj(doc) = json::parse(&special.to_json()).unwrap() else {
        panic!()
    };
    let Value::Arr(rows) = &doc["clusters"] else {
        panic!()
    };
    let Value::Obj(row) = &rows[0] else { panic!() };
    assert_eq!(row["name"], Value::Str(label.into()));
    let md = special.to_markdown();
    assert!(md.contains("a&#124;b\\u000a\\u000d\\u0009\"&#92;&#60;tag&#62;&#38;\\u0000\\u2028⏱"));
    assert!(!md.contains("<tag>"));
}
