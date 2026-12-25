use crate::lint_uncompute::TempDir;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};

fn scoped_rc_files() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(examples_dir().join("scoped"))
        .expect("scoped dir")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(!names.is_empty());
    names
}

fn collect_files(root: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).expect("read_dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            collect_files(&path, ext, out);
        } else if path.extension().is_some_and(|x| x == ext) {
            out.push(path);
        }
    }
}

fn check_html_links(root: &Path) {
    let mut htmls = Vec::new();
    collect_files(root, "html", &mut htmls);
    assert!(!htmls.is_empty());
    for file in &htmls {
        let text = fs::read_to_string(file).expect("read html");
        assert!(
            !text.contains("http://") && !text.contains("https://"),
            "{}: HTML must be self-contained with zero external URLs",
            file.display()
        );
        let dir = file.parent().expect("parent");
        let mut rest = text.as_str();
        while let Some(pos) = rest.find("href=\"") {
            let after = &rest[pos + 6..];
            let end = after.find('"').expect("closing quote");
            let href = &after[..end];
            rest = &after[end + 1..];
            assert!(
                !href.starts_with('/') && !href.contains("://"),
                "{}: non-relative href {href:?}",
                file.display()
            );
            let target = href.split('#').next().unwrap_or(href);
            if !target.is_empty() {
                let resolved = dir.join(target);
                assert!(
                    resolved.is_file(),
                    "{}: broken HTML href {href:?} -> {}",
                    file.display(),
                    resolved.display()
                );
            }
        }
    }
}

fn check_md_links(root: &Path) {
    let mut mds = Vec::new();
    collect_files(root, "md", &mut mds);
    assert!(!mds.is_empty());
    for file in &mds {
        let text = fs::read_to_string(file).expect("read md");
        let dir = file.parent().expect("parent");
        let mut in_fence = false;
        for line in text.lines() {
            if line.trim_start().starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            let bytes = line.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b']'
                    && bytes.get(i + 1) == Some(&b'(')
                    && let Some(rel_end) = line[i + 2..].find(')')
                {
                    let target = &line[i + 2..i + 2 + rel_end];
                    let file_part = target.split('#').next().unwrap_or(target);
                    if !file_part.is_empty() && !file_part.contains("://") {
                        let resolved = dir.join(file_part);
                        assert!(
                            resolved.is_file(),
                            "{}: broken Markdown link ({target}) -> {}",
                            file.display(),
                            resolved.display()
                        );
                    }
                    i += 2 + rel_end + 1;
                    continue;
                }
                i += 1;
            }
        }
    }
}

fn has_all(text: &str, wants: &[&str]) {
    for want in wants {
        assert!(text.contains(want), "missing {want:?}\n{text}");
    }
}

#[test]
fn doc_scoped_examples_both_formats_and_links() {
    let scoped = examples_dir().join("scoped");
    let out = TempDir::new("doc-scoped-out");
    let r = recant(&[
        "doc",
        scoped.to_str().expect("utf8"),
        "--out",
        out.path().to_str().expect("utf8"),
        "--format",
        "both",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");

    let expected = scoped_rc_files();
    let index_md = fs::read_to_string(out.path().join("index.md")).expect("index.md");
    let index_html = fs::read_to_string(out.path().join("index.html")).expect("index.html");
    for rc in &expected {
        let stem = rc.strip_suffix(".rc").expect(".rc");
        let md = out.path().join(format!("modules/{stem}.md"));
        let html = out.path().join(format!("modules/{stem}.html"));
        assert!(md.is_file() && fs::metadata(&md).unwrap().len() > 0, "{rc}");
        assert!(
            html.is_file() && fs::metadata(&html).unwrap().len() > 0,
            "{rc}"
        );
        assert!(index_md.contains(&format!("(modules/{stem}.md)")), "{rc}");
        assert!(
            index_html.contains(&format!("href=\"modules/{stem}.html\"")),
            "{rc}"
        );
    }

    check_html_links(out.path());
    check_md_links(out.path());

    let sec_md = fs::read_to_string(out.path().join("modules/secret_arx_mac.md")).unwrap();
    let sec_html = fs::read_to_string(out.path().join("modules/secret_arx_mac.html")).unwrap();
    has_all(
        &sec_md,
        &[
            "`secret`",
            "secret struct State s",
            "ensures k == old(k)",
            "requires out == 0",
            "Energy upper bound:",
            "CALIBRATED",
        ],
    );
    has_all(
        &sec_html,
        &["class=\"badge secret\"", "ensures k == old(k)"],
    );

    let fei_md = fs::read_to_string(out.path().join("modules/with_feistel.md")).unwrap();
    let fei_html = fs::read_to_string(out.path().join("modules/with_feistel.html")).unwrap();
    has_all(
        &fei_md,
        &[
            "#[budget(erased_bits <= 0, data <= 38, control <= 45)]",
            "#[budget(data <= 173)]",
            "ensures s.l == old(s.r)",
        ],
    );
    assert!(
        fei_html.contains("#[budget(erased_bits &lt;= 0, data &lt;= 38, control &lt;= 45)]"),
        "{fei_html}"
    );

    let imp_md = fs::read_to_string(out.path().join("modules/q16_import.md")).unwrap();
    let imp_html = fs::read_to_string(out.path().join("modules/q16_import.html")).unwrap();
    assert!(imp_md.contains("[q16_sat.rc](q16_sat.md)"), "{imp_md}");
    assert!(imp_html.contains("href=\"q16_sat.html\""), "{imp_html}");

    let lp_md = fs::read_to_string(out.path().join("modules/loop_inductive.md")).unwrap();
    has_all(
        &lp_md,
        &[
            "Edition: `2026`",
            "invariant i <= n",
            "decreases n - i",
            "Energy upper bound:",
        ],
    );
}

#[test]
fn doc_nested_directories_and_library_module_links() {
    let root = TempDir::new("doc-nested-src");
    let sub = root.path().join("sub");
    fs::create_dir_all(&sub).expect("mkdir sub");
    fs::write(
        sub.join("helper.rc"),
        "//! Reusable library helper.\n/// Adds two words.\nprocedure bump(u32 a, u32 b)\n  ensures b == old(b)\n  a += b\n",
    )
    .expect("write helper");
    fs::write(
        root.path().join("entry.rc"),
        "//! Entry module importing helper.\nimport \"sub/helper.rc\"\nu32 x\nu32 y\nprocedure main\n  call bump(x, y)\n",
    )
    .expect("write entry");

    let out = TempDir::new("doc-nested-out");
    let r = recant(&[
        "doc",
        root.path().to_str().expect("utf8"),
        "--out",
        out.path().to_str().expect("utf8"),
        "--format",
        "both",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    check_html_links(out.path());
    check_md_links(out.path());

    let entry_md = fs::read_to_string(out.path().join("modules/entry.md")).unwrap();
    let helper_md = fs::read_to_string(out.path().join("modules/sub/helper.md")).unwrap();
    let helper_html = fs::read_to_string(out.path().join("modules/sub/helper.html")).unwrap();
    assert!(entry_md.contains("[sub/helper.rc](sub/helper.md)"));
    has_all(
        &helper_md,
        &[
            "[Index](../../index.md)",
            "Reusable library helper.",
            "Adds two words.",
        ],
    );
    assert!(helper_html.contains("href=\"../../index.html\""));
}

#[test]
fn doc_comments_html_escaping_and_check_compatibility() {
    let src = "\
//! Module summary with <script>alert(1)</script> & special chars.
//! Second line of module docs.
// run: [0, 0, 0, 0] m [1, 2, 3, 4] -> [1, 0, 0x04040404, 0] m [1, 2, 3, 4]

edition \"2026\"

/// Magic constant <0x10 & >0.
const LIMIT = 4

/// Pair <a, b> holding public & secret data.
struct Pair { u32 pub_v, secret u32 sec_v }

/// Secret key array <4> & protected.
secret array u32 keys[LIMIT]

/// Global counter & accumulator.
u32 acc

/// Global secret pair.
secret struct Pair st

/// Mixes `k < 10` & updates `s` reversibly.
#[deny(thermodynamic_loss)]
#[budget(erased_bits <= 0, data <= 30)]
procedure mix(secret struct Pair s, secret u32 k)
  requires k < 100
  ensures k == old(k)
  s.sec_v += k;
  s.sec_v rotl= 3;
  s.sec_v ^= k;
  s.sec_v += k;
  s.sec_v rotl= 5;
  s.sec_v ^= k;
  s.sec_v += k;
  s.sec_v rotl= 7;
  s.sec_v ^= k;
  s.sec_v += k;
  s.sec_v rotl= 11;
  s.sec_v ^= k;
  s.sec_v += k;
  s.sec_v rotl= 13;
  s.sec_v ^= k

/// Entry point calling `mix` & verifying <bounds>.
procedure main
  with let secret kw: u32 = 0; kw <=> keys[0] do call mix(st, kw) end;
  acc += 1
";
    let f = Temp::with("doc_comments.rc", src);
    let p = f.path().to_str().expect("utf8");
    let chk = recant(&["check", p]);
    assert_eq!((chk.code, chk.err.as_str()), (Exit::Ok, ""), "{chk:?}");

    let out = TempDir::new("doc-comments-out");
    let r = recant(&[
        "doc",
        p,
        "--out",
        out.path().to_str().expect("utf8"),
        "--format",
        "both",
        "--json",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let disk_json = fs::read_to_string(out.path().join("doc.json")).unwrap();
    assert_eq!(r.out, disk_json);
    has_all(
        &r.out,
        &[
            "\"edition\":\"2026\"",
            "\"deny\":[\"thermodynamic_loss\"]",
            "\"class\":\"erased_bits\",\"limit\":0",
            "\"kind\":\"bounded\"",
        ],
    );

    let stem = f.path().file_stem().unwrap().to_str().unwrap();
    let html = fs::read_to_string(out.path().join(format!("modules/{stem}.html"))).unwrap();
    let md = fs::read_to_string(out.path().join(format!("modules/{stem}.md"))).unwrap();
    has_all(
        &md,
        &[
            "Module summary with <script>alert(1)</script> & special chars.",
            "Magic constant <0x10 & >0.",
            "Pair <a, b> holding public & secret data.",
            "Secret key array <4> & protected.",
            "Global counter & accumulator.",
            "Mixes `k < 10` & updates `s` reversibly.",
            "#[deny(thermodynamic_loss)]",
        ],
    );
    assert!(!html.contains("<script>"), "unescaped script tag in {html}");
    has_all(
        &html,
        &[
            "&lt;script&gt;alert(1)&lt;/script&gt; &amp; special chars.",
            "Magic constant &lt;0x10 &amp; &gt;0.",
            "requires k &lt; 100",
            "#[deny(thermodynamic_loss)]",
        ],
    );
    check_html_links(out.path());
    check_md_links(out.path());
}

#[test]
fn doc_json_stdout_format_modes_and_errors() {
    let feistel = examples_dir().join("scoped/with_feistel.rc");
    let fp = feistel.to_str().expect("utf8");
    let r = recant(&["doc", fp, "--json"]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(r.out.starts_with("{\"label\":"), "{}", r.out);
    has_all(&r.out, &["\"name\":\"round\"", "\"erased_bits\":0"]);

    let unb = Temp::with(
        "unbounded_doc.rc",
        "x\nprocedure spin\n  from x == 0 do\n    x ^= 1\n  loop\n    skip\n  until x == 0\nprocedure main\n  call spin\n",
    );
    let up = unb.path().to_str().expect("utf8");
    for (flags, needle) in [
        (&["--json"][..], "\"kind\":\"unbounded\""),
        (&[], "Unbounded:"),
        (&["--format", "html"], "class=\"badge unbounded\""),
    ] {
        let mut args = vec!["doc", up];
        args.extend_from_slice(flags);
        let r = recant(&args);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{flags:?}: {r:?}");
        assert!(r.out.contains(needle), "{flags:?}: {}", r.out);
    }

    let md_out = TempDir::new("doc-md-only");
    let md_str = md_out.path().to_str().expect("utf8");
    let r = recant(&["doc", fp, "--out", md_str, "--format", "md"]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(md_out.path().join("index.md").is_file());
    assert!(md_out.path().join("modules/with_feistel.md").is_file());
    assert!(!md_out.path().join("index.html").exists());

    let idx_dir = TempDir::new("doc-index-collision");
    let idx_src = idx_dir.path().join("src");
    let idx_out = idx_dir.path().join("out");
    fs::create_dir_all(&idx_src).expect("mkdir");
    fs::write(
        idx_src.join("index.rc"),
        "//! Module named index.\nprocedure main\n  skip\n",
    )
    .unwrap();
    fs::write(
        idx_src.join("other.rc"),
        "//! Other module.\nprocedure main\n  skip\n",
    )
    .unwrap();
    let r = recant(&[
        "doc",
        idx_src.to_str().unwrap(),
        "--out",
        idx_out.to_str().unwrap(),
        "--format",
        "both",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let root_md = fs::read_to_string(idx_out.join("index.md")).unwrap();
    has_all(&root_md, &["# Recant Documentation", "modules/index.md"]);
    let mod_md = fs::read_to_string(idx_out.join("modules/index.md")).unwrap();
    assert!(mod_md.contains("[Index](../index.md)"), "{mod_md}");
    assert!(idx_out.join("index.html").is_file() && idx_out.join("modules/index.html").is_file());

    let bad_nomain = Temp::with(
        "bad_nomain.rc",
        "u32 x\nprocedure foo\n  if x == 0 then\n    skip\n",
    );
    let r = recant(&["doc", bad_nomain.path().to_str().unwrap()]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    assert!(!r.err.contains("found `procedure`") && !r.err.contains(":5:1:"));

    let missing = Temp::new("no_such_doc.rc");
    let r = recant(&["doc", missing.path().to_str().unwrap()]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");

    let r = recant(&["doc", fp, "--format", "pdf"]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    assert!(r.err.contains("unknown format `pdf`"), "{r:?}");

    let bad = Temp::with("bad_doc.rc", "procedure main\n  x += \n");
    let r = recant(&["doc", bad.path().to_str().unwrap()]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    assert!(!r.err.is_empty(), "{r:?}");

    let empty_dir = TempDir::new("doc-empty-dir");
    let r = recant(&["doc", empty_dir.path().to_str().unwrap()]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
}
