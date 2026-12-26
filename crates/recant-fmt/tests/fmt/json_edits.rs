use crate::cli_fixture::{DIRTY, Temp, run, status, stdin, text};
use recant_fmt::{
    JsonEntry, TextEdit, apply_edits, format_json_with_edits, format_lines, format_str,
};
use recant_syntax::render::string;

#[test]
fn edit_reports_extend_the_exact_v1_bytes_only_for_changed_files() {
    let temp = Temp::new();
    let dirty = "x\nprocedure main\n  skip";
    let clean = format_str(dirty).unwrap();
    temp.put("a.rc", &clean);
    temp.put("b.rc", dirty);
    for (mode, flags, code) in [
        ("check", &["--check"][..], 1),
        ("diff", &["--diff"][..], 1),
        ("write", &[][..], 0),
    ] {
        let args = [flags, &["--json", "b.rc", "a.rc"]].concat();
        let plain = run(&temp, &args);
        status(&plain, code);
        assert!(plain.stderr.is_empty());
        let plain = text(&plain.stdout);
        let diff = if mode == "diff" {
            format!(
                ",\"diff\":{}",
                string(&recant_fmt::unified_diff("b.rc", dirty, &clean))
            )
        } else {
            String::new()
        };
        let prefix = format!(
            "{{\"schema\":\"recant.fmt.v1\",\"mode\":\"{mode}\",\"clean\":false,\"checked\":2,\"changed\":1,\"files\":[{{\"path\":\"a.rc\",\"changed\":false}},{{\"path\":\"b.rc\",\"changed\":true{diff}"
        );
        assert_eq!(plain, format!("{prefix}}}]}}\n"));
        temp.put("b.rc", dirty);
        let with_edits = run(&temp, &[args.as_slice(), &["--edits"]].concat());
        status(&with_edits, code);
        assert!(with_edits.stderr.is_empty());
        let edits =
            r#","edits":[{"start_byte":23,"end_byte":23,"start_line":3,"end_line":3,"text":"\n"}]"#;
        assert_eq!(text(&with_edits.stdout), format!("{prefix}{edits}}}]}}\n"));
        assert_eq!(
            temp.read("b.rc"),
            if mode == "write" { &clean } else { dirty }
        );
    }
    let clean_report = run(&temp, &["--edits", "--json", "--check", "b.rc"]);
    status(&clean_report, 0);
    assert!(!text(&clean_report.stdout).contains("\"edits\""));
}

fn decode_whitespace_edit(fields: &str) -> TextEdit {
    let (start, fields) = fields
        .strip_prefix("\"start_byte\":")
        .unwrap()
        .split_once(",\"end_byte\":")
        .unwrap();
    let (end, fields) = fields.split_once(",\"start_line\":").unwrap();
    let (first, fields) = fields.split_once(",\"end_line\":").unwrap();
    let (last, encoded) = fields.split_once(",\"text\":").unwrap();
    let text = encoded
        .strip_prefix('"')
        .unwrap()
        .strip_suffix('"')
        .unwrap()
        .replace("\\n", "\n");
    assert_eq!(string(&text), encoded);
    TextEdit {
        start_byte: start.parse().unwrap(),
        end_byte: end.parse().unwrap(),
        start_line: first.parse().unwrap(),
        end_line: last.parse().unwrap(),
        text,
    }
}

#[test]
fn json_spans_reconstruct_the_actual_range_output() {
    let source = "edition \"2027\"\r\n\r\nx:u32\r\nfn main(){x+=1}\r\n";
    let args = ["--lines=4:4", "--check", "--json", "--edits", "-"];
    let output = stdin(&args, source);
    status(&output, 1);
    assert!(output.stderr.is_empty());
    let (_, array) = text(&output.stdout).split_once(",\"edits\":[{").unwrap();
    let edits: Vec<_> = array
        .strip_suffix("}]}]}\n")
        .unwrap()
        .split("},{")
        .map(decode_whitespace_edit)
        .collect();
    assert!(edits.len() > 1);
    assert!(edits.iter().all(|e| (e.start_line, e.end_line) == (4, 4)));
    let restored = apply_edits(source, &edits).unwrap();
    assert_eq!(restored, format_lines(source, 4, 4).unwrap());
    assert_eq!(
        restored,
        source.replace("fn main(){x+=1}\r\n", "fn main() {\n  x += 1\n}\n")
    );
}

#[test]
fn report_escapes_replacement_text_and_omits_clean_edits() {
    let edits = recant_fmt::format_edits("", "\"λ\\\t\r\n\u{1}");
    let entry = JsonEntry {
        path: "-",
        changed: true,
        diff: None,
    };
    let clean = JsonEntry {
        changed: false,
        ..entry
    };
    let json = format_json_with_edits("check", &[(entry, &edits), (clean, &edits)]);
    assert_eq!(json.matches("\"edits\":").count(), 1);
    assert!(json.contains(&format!("\"text\":{}", string(&edits[0].text))));
    assert_eq!(json.lines().count(), 1);
}

#[test]
fn edits_require_json_and_may_appear_once() {
    for args in [
        &["--edits", "-"][..],
        &["--edits", "--json", "--check", "--edits", "-"],
    ] {
        let out = stdin(args, DIRTY);
        status(&out, 2);
        assert!(out.stdout.is_empty());
        assert!(
            text(&out.stderr)
                .lines()
                .next()
                .unwrap()
                .contains("--edits")
        );
    }
}
