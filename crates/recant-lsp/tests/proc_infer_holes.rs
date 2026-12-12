#![doc = "Language server hover, definition, signature help, and diagnostics for procedure call const holes."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

fn run_lsp(uri: &str, source: &str, requests: &[(usize, &str, &str)]) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |message: String| {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.into());
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":{},"languageId":"recant","version":1,"text":{}}}}}}}"#,
        string(uri),
        string(source)
    ));
    for &(id, method, marker) in requests {
        let end = source
            .find(marker)
            .unwrap_or_else(|| panic!("missing `{marker}`"))
            + marker.len();
        let position = end - usize::from(matches!(method, "hover" | "definition"));
        let prefix = &source[..position];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            string(uri)
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn proc_call_holes_lsp_hover_definition_signature_and_clean_diagnostics() {
    let std_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/number_showcase.rc")
        .canonicalize()
        .unwrap();
    let uri = format!("file://{}", std_dir.display());
    let source = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "const POLY8: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8]\n",
        "const NTT8: [u32; 8] = num::ntt_ref::<_, 3329, 749>(POLY8)\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  bins ^= POLY8\n",
        "  cant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "  recant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "  bins ^= POLY8\n",
        "}\n",
    );
    let output = run_lsp(
        &uri,
        source,
        &[
            (2, "hover", "cant num::ntt_radix2"),
            (3, "definition", "cant num::ntt_radix2"),
            (4, "hover", "recant num::ntt_radix2"),
            (5, "definition", "recant num::ntt_radix2"),
            (6, "signatureHelp", "cant num::ntt_radix2::<"),
            (7, "signatureHelp", "cant num::ntt_radix2::<_, 3329, 749>("),
            (8, "signatureHelp", "recant num::ntt_radix2::<_, "),
            (9, "hover", "cant num::ntt_radix2::<_"),
            (10, "definition", "cant num::ntt_radix2::<_"),
            (11, "hover", "(&mut bins"),
            (12, "definition", "(&mut bins"),
        ],
    );
    assert!(
        output.contains(r#""diagnostics":[]"#),
        "expected zero diagnostics: {output}"
    );
    for id in [2, 3, 4, 5, 6, 7, 8, 11, 12] {
        assert!(
            !output.contains(&format!(r#""id":{id},"result":null"#)),
            "expected non-null response for id {id}: {output}"
        );
    }
    let hover_hole = output
        .split(r#""id":9,"#)
        .nth(1)
        .and_then(|rest| rest.split(r#""id":10,"#).next())
        .unwrap_or("");
    assert!(
        !hover_hole.contains("**const"),
        "unbound `_` hover should not resolve a const symbol: {hover_hole}"
    );
    assert!(
        output.contains(r#""id":10,"jsonrpc":"2.0","result":null"#),
        "unbound `_` definition should be null: {output}"
    );
    assert!(
        output.contains("fn ntt_radix2<const N: u32, const Q: u32, const ROOT: u32>"),
        "{output}"
    );
    assert!(output.contains("number.rc"), "{output}");
}

#[test]
fn proc_call_holes_lsp_reports_diagnostics_and_resolves_bound_const_underscore() {
    let std_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/number_showcase.rc")
        .canonicalize()
        .unwrap();
    let uri = format!("file://{}", std_dir.display());

    let bad_hole = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  cant num::ntt_radix2::<8, _, 749>(&mut bins)\n",
        "}\n",
    );
    let out_hole = run_lsp(&uri, bad_hole, &[]);
    assert!(out_hole.contains("R-WF-017"), "{out_hole}");
    assert!(
        out_hole.contains("cannot infer const parameter"),
        "{out_hole}"
    );

    let bound_bad = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "const _: u32 = 9\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  cant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "}\n",
    );
    let out_bound_bad = run_lsp(&uri, bound_bad, &[]);
    assert!(out_bound_bad.contains("R-WF-014"), "{out_bound_bad}");

    let bound_ok = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "const _: u32 = 8\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  cant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "}\n",
    );
    let out_bound_ok = run_lsp(
        &uri,
        bound_ok,
        &[
            (2, "hover", "cant num::ntt_radix2::<_"),
            (3, "definition", "cant num::ntt_radix2::<_"),
        ],
    );
    assert!(
        out_bound_ok.contains(r#""diagnostics":[]"#),
        "{out_bound_ok}"
    );
    assert!(
        !out_bound_ok.contains(r#""id":2,"result":null"#),
        "{out_bound_ok}"
    );
    assert!(
        !out_bound_ok.contains(r#""id":3,"result":null"#),
        "{out_bound_ok}"
    );
    assert!(out_bound_ok.contains("Value: `8`"), "{out_bound_ok}");
}
