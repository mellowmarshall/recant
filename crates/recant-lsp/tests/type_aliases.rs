#![doc = "Qualified module and alias requests through the language server protocol."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn aliases_and_module_members_resolve_over_stdio() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/qualified_aliases.rc")
        .canonicalize()
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    let uri = format!("file://{}", path.display());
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
        string(&uri),
        string(&source)
    ));
    for (id, method, marker) in [
        (2, "definition", "type Word = a::Word"),
        (3, "hover", "x: Word"),
        (4, "completion", "cant a::"),
        (5, "signatureHelp", "cant a::step("),
        (6, "definition", "b::Mode::Idle"),
        (7, "completion", "b::Mode::"),
        (8, "hover", "cant b::step"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        let position = if matches!(method, "hover" | "definition") {
            end - 1
        } else {
            end
        };
        let prefix = &source[..position];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            string(&uri)
        ));
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":9,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        string(&uri)
    ));
    send(r#"{"jsonrpc":"2.0","id":10,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    for id in 2..=9 {
        assert!(
            !output.contains(&format!(r#""id":{id},"result":null"#)),
            "{output}"
        );
    }
    for want in [
        "alias_a.rc",
        "alias_b.rc",
        "type alias",
        "type Word = u32",
        "fn step(x: &mut Word)",
        r#""label":"Idle""#,
        r#""label":"step""#,
        r#""name":"AliasEnum""#,
        r#""diagnostics":[]"#,
    ] {
        assert!(output.contains(want), "missing {want}: {output}");
    }
}

#[test]
fn lsp_resolves_qualified_and_aliased_struct_fields_and_blocks_private_leaks() {
    let dir = std::env::temp_dir().join(format!(
        "recant-lsp-fields-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("leaf.rc"),
        "edition \"2027\"\nconst N = 3\nstruct Leaf { lv: u32 }\nfn bump(x: &mut u32) { x += N }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("a.rc"),
        "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct State { v: u32 }\nfn helper(x: &mut u32) { cant leaf::bump(x) }\n",
    )
    .unwrap();
    let main_path = dir.join("main.rc");
    let source = concat!(
        "edition \"2027\"\n",
        "import \"a.rc\" as a\n",
        "import \"a.rc\"\n",
        "struct LocalSt { f: u32 }\n",
        "type LocalAlias = LocalSt\n",
        "type QualAlias = a::State\n",
        "sa: a::State\n",
        "sal: LocalAlias\n",
        "sqa: QualAlias\n",
        "fn main() {\n",
        "  sa.v += 1\n",
        "  sal.f += 1\n",
        "  sqa.v += 1\n",
        "  sa.v += a::leaf::N\n",
        "  sa.v += leaf::N\n",
        "}\n",
    );
    std::fs::write(&main_path, source).unwrap();
    let canon = main_path.canonicalize().unwrap();
    let uri = format!("file://{}", canon.display());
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
        string(&uri),
        string(source)
    ));
    let reqs = [
        (2, "definition", "sa.v", true),
        (3, "hover", "sa.v", true),
        (4, "completion", "sa.", false),
        (5, "definition", "sal.f", true),
        (6, "hover", "sal.f", true),
        (7, "completion", "sal.", false),
        (8, "definition", "sqa.v", true),
        (9, "hover", "sqa.v", true),
        (10, "completion", "sqa.", false),
        (11, "definition", "a::leaf::N", true),
        (12, "completion", "a::leaf::", false),
        (13, "definition", "leaf::N", true),
        (14, "completion", "leaf::", false),
    ];
    for (id, method, marker, on_last) in reqs {
        let end = source.find(marker).unwrap() + marker.len();
        let position = if on_last { end - 1 } else { end };
        let prefix = &source[..position];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            string(&uri)
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":15,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    for id in 2..=10 {
        let line = output
            .lines()
            .find(|l| l.contains(&format!(r#""id":{id},"#)))
            .unwrap_or(&output);
        assert!(
            !line.contains(r#""result":null"#) && !line.contains(r#""result":[]"#),
            "id {id} failed:\n{line}"
        );
    }
    for (id, want) in [
        (2, "a.rc"),
        (3, "v: u32"),
        (4, r#""label":"v""#),
        (5, "main.rc"),
        (6, "f: u32"),
        (7, r#""label":"f""#),
        (8, "a.rc"),
        (9, "v: u32"),
        (10, r#""label":"v""#),
        (11, r#""result":null"#),
        (12, r#""result":[]"#),
        (13, r#""result":null"#),
        (14, r#""result":[]"#),
    ] {
        let line = output
            .lines()
            .find(|l| l.contains(&format!(r#""id":{id},"#)))
            .unwrap_or(&output);
        assert!(line.contains(want), "id {id} missing {want} in:\n{line}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
