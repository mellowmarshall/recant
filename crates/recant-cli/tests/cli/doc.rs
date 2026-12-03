//! End-to-end tests for `recant doc` (#1118) against the real `recant` binary.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};

fn scoped_rc_files() -> Vec<String> {
    let dir = examples_dir().join("scoped");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("scoped dir")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| {
            p.file_name()
                .expect("file name")
                .to_string_lossy()
                .into_owned()
        })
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
                if bytes[i] == b']' && bytes.get(i + 1) == Some(&b'(') {
                    let start = i + 2;
                    if let Some(rel_end) = line[start..].find(')') {
                        let target = &line[start..start + rel_end];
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
                        i = start + rel_end + 1;
                        continue;
                    }
                }
                i += 1;
            }
        }
    }
}

#[test]
fn doc_scoped_examples_both_formats_and_links() {
    let scoped = examples_dir().join("scoped");
    let out = Temp::new("doc-scoped-out");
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
    assert!(out.path().join("index.md").is_file());
    assert!(out.path().join("index.html").is_file());
    let index_md = fs::read_to_string(out.path().join("index.md")).expect("index.md");
    let index_html = fs::read_to_string(out.path().join("index.html")).expect("index.html");
    for rc in &expected {
        let stem = rc.strip_suffix(".rc").expect(".rc");
        let md = out.path().join(format!("modules/{stem}.md"));
        let html = out.path().join(format!("modules/{stem}.html"));
        assert!(
            md.is_file() && fs::metadata(&md).expect("md").len() > 0,
            "{rc}"
        );
        assert!(
            html.is_file() && fs::metadata(&html).expect("html").len() > 0,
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

    // secret_arx_mac.rc: secret qualifiers, contracts, energy bounds
    let sec_md = fs::read_to_string(out.path().join("modules/secret_arx_mac.md")).expect("sec md");
    let sec_html =
        fs::read_to_string(out.path().join("modules/secret_arx_mac.html")).expect("sec html");
    assert!(sec_md.contains("`secret`"), "{sec_md}");
    assert!(sec_md.contains("secret struct State s"), "{sec_md}");
    assert!(sec_md.contains("ensures k == old(k)"), "{sec_md}");
    assert!(sec_md.contains("requires out == 0"), "{sec_md}");
    assert!(sec_md.contains("Energy upper bound:"), "{sec_md}");
    assert!(sec_md.contains("CALIBRATED"), "{sec_md}");
    assert!(sec_html.contains("class=\"badge secret\""), "{sec_html}");
    assert!(sec_html.contains("ensures k == old(k)"), "{sec_html}");

    // with_feistel.rc: #[budget(...)] attributes, contracts, static energy bounds
    let fei_md = fs::read_to_string(out.path().join("modules/with_feistel.md")).expect("fei md");
    let fei_html =
        fs::read_to_string(out.path().join("modules/with_feistel.html")).expect("fei html");
    assert!(
        fei_md.contains("#[budget(erased_bits <= 0, data <= 38, control <= 45)]"),
        "{fei_md}"
    );
    assert!(fei_md.contains("#[budget(data <= 173)]"), "{fei_md}");
    assert!(fei_md.contains("ensures s.l == old(s.r)"), "{fei_md}");
    assert!(
        fei_html.contains("#[budget(erased_bits &lt;= 0, data &lt;= 38, control &lt;= 45)]"),
        "{fei_html}"
    );

    let imp_md = fs::read_to_string(out.path().join("modules/q16_import.md")).expect("imp md");
    let imp_html =
        fs::read_to_string(out.path().join("modules/q16_import.html")).expect("imp html");
    assert!(imp_md.contains("[q16_sat.rc](q16_sat.md)"), "{imp_md}");
    assert!(imp_html.contains("href=\"q16_sat.html\""), "{imp_html}");

    let lp_md = fs::read_to_string(out.path().join("modules/loop_inductive.md")).expect("lp md");
    assert!(lp_md.contains("Edition: `2026`"), "{lp_md}");
    assert!(lp_md.contains("invariant i <= n"), "{lp_md}");
    assert!(lp_md.contains("decreases n - i"), "{lp_md}");
    assert!(lp_md.contains("Energy upper bound:"), "{lp_md}");

    let _ = fs::remove_dir_all(out.path());
}

#[test]
fn doc_nested_directories_and_library_module_links() {
    let root = Temp::new("doc-nested-src");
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

    let out = Temp::new("doc-nested-out");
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

    let entry_md = fs::read_to_string(out.path().join("modules/entry.md")).expect("entry.md");
    let helper_md =
        fs::read_to_string(out.path().join("modules/sub/helper.md")).expect("helper.md");
    let helper_html =
        fs::read_to_string(out.path().join("modules/sub/helper.html")).expect("helper.html");
    assert!(
        entry_md.contains("[sub/helper.rc](sub/helper.md)"),
        "{entry_md}"
    );
    assert!(helper_md.contains("[Index](../../index.md)"), "{helper_md}");
    assert!(
        helper_html.contains("href=\"../../index.html\""),
        "{helper_html}"
    );
    assert!(
        helper_md.contains("Reusable library helper."),
        "{helper_md}"
    );
    assert!(helper_md.contains("Adds two words."), "{helper_md}");

    let _ = fs::remove_dir_all(root.path());
    let _ = fs::remove_dir_all(out.path());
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

    // Must still pass `recant check` completely unchanged.
    let chk = recant(&["check", p]);
    assert_eq!((chk.code, chk.err.as_str()), (Exit::Ok, ""), "{chk:?}");

    let out = Temp::new("doc-comments-out");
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

    // Verify JSON printed to stdout AND written to doc.json.
    let doc_json_disk = fs::read_to_string(out.path().join("doc.json")).expect("doc.json");
    assert_eq!(r.out, doc_json_disk);
    assert!(r.out.contains("\"edition\":\"2026\""), "{}", r.out);
    assert!(
        r.out.contains("\"deny\":[\"thermodynamic_loss\"]"),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("\"class\":\"erased_bits\",\"limit\":0"),
        "{}",
        r.out
    );
    assert!(r.out.contains("\"kind\":\"bounded\""), "{}", r.out);

    let stem = f.path().file_stem().expect("stem").to_str().expect("utf8");
    let html = fs::read_to_string(out.path().join(format!("modules/{stem}.html"))).expect("html");
    let md = fs::read_to_string(out.path().join(format!("modules/{stem}.md"))).expect("md");

    // Doc comments extracted accurately
    assert!(md.contains("Module summary with <script>alert(1)</script> & special chars."));
    assert!(md.contains("Magic constant <0x10 & >0."));
    assert!(md.contains("Pair <a, b> holding public & secret data."));
    assert!(md.contains("Secret key array <4> & protected."));
    assert!(md.contains("Global counter & accumulator."));
    assert!(md.contains("Mixes `k < 10` & updates `s` reversibly."));
    assert!(md.contains("#[deny(thermodynamic_loss)]"));

    // HTML special characters are escaped safely (no raw <script>)
    assert!(!html.contains("<script>"), "unescaped script tag in {html}");
    assert!(
        html.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; special chars."),
        "{html}"
    );
    assert!(
        html.contains("Magic constant &lt;0x10 &amp; &gt;0."),
        "{html}"
    );
    assert!(html.contains("requires k &lt; 100"), "{html}");
    assert!(html.contains("#[deny(thermodynamic_loss)]"), "{html}");

    check_html_links(out.path());
    check_md_links(out.path());
    let _ = fs::remove_dir_all(out.path());
}

#[test]
fn doc_json_stdout_format_modes_and_errors() {
    let feistel = examples_dir().join("scoped/with_feistel.rc");
    let fp = feistel.to_str().expect("utf8");

    // --json without --out prints structured JSON to stdout
    let r = recant(&["doc", fp, "--json"]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(r.out.starts_with("{\"label\":"), "{}", r.out);
    assert!(r.out.contains("\"name\":\"round\""), "{}", r.out);
    assert!(r.out.contains("\"erased_bits\":0"), "{}", r.out);

    // Explicit unbounded cost reason in JSON, Markdown, and HTML
    let unb = Temp::with(
        "unbounded_doc.rc",
        "x\nprocedure spin\n  from x == 0 do\n    x ^= 1\n  loop\n    skip\n  until x == 0\nprocedure main\n  call spin\n",
    );
    let up = unb.path().to_str().expect("utf8");
    let r_unb_json = recant(&["doc", up, "--json"]);
    assert_eq!(
        (r_unb_json.code, r_unb_json.err.as_str()),
        (Exit::Ok, ""),
        "{r_unb_json:?}"
    );
    assert!(
        r_unb_json.out.contains("\"kind\":\"unbounded\""),
        "{}",
        r_unb_json.out
    );
    let r_unb_md = recant(&["doc", up]);
    assert_eq!(
        (r_unb_md.code, r_unb_md.err.as_str()),
        (Exit::Ok, ""),
        "{r_unb_md:?}"
    );
    assert!(r_unb_md.out.contains("Unbounded:"), "{}", r_unb_md.out);
    let r_unb_html = recant(&["doc", up, "--format", "html"]);
    assert_eq!(
        (r_unb_html.code, r_unb_html.err.as_str()),
        (Exit::Ok, ""),
        "{r_unb_html:?}"
    );
    assert!(
        r_unb_html.out.contains("class=\"badge unbounded\""),
        "{}",
        r_unb_html.out
    );

    // --format md only writes .md files
    let md_out = Temp::new("doc-md-only");
    let r = recant(&[
        "doc",
        fp,
        "--out",
        md_out.path().to_str().expect("utf8"),
        "--format",
        "md",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(md_out.path().join("index.md").is_file());
    assert!(md_out.path().join("modules/with_feistel.md").is_file());
    assert!(!md_out.path().join("index.html").exists());
    let _ = fs::remove_dir_all(md_out.path());

    // Root index.rc does not overwrite site index.md / index.html
    let idx_dir = Temp::new("doc-index-collision");
    let idx_src = idx_dir.path().join("src");
    let idx_out = idx_dir.path().join("out");
    fs::create_dir_all(&idx_src).expect("mkdir");
    fs::write(
        idx_src.join("index.rc"),
        "//! Module named index.\nprocedure main\n  skip\n",
    )
    .expect("write index.rc");
    fs::write(
        idx_src.join("other.rc"),
        "//! Other module.\nprocedure main\n  skip\n",
    )
    .expect("write other.rc");
    let r = recant(&[
        "doc",
        idx_src.to_str().expect("utf8"),
        "--out",
        idx_out.to_str().expect("utf8"),
        "--format",
        "both",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let root_md = fs::read_to_string(idx_out.join("index.md")).expect("root index.md");
    assert!(root_md.contains("# Recant Documentation"), "{root_md}");
    assert!(root_md.contains("modules/index.md"), "{root_md}");
    let mod_md = fs::read_to_string(idx_out.join("modules/index.md")).expect("modules/index.md");
    assert!(mod_md.contains("[Index](../index.md)"), "{mod_md}");
    assert!(idx_out.join("index.html").is_file());
    assert!(idx_out.join("modules/index.html").is_file());
    let _ = fs::remove_dir_all(idx_dir.path());

    // Syntax error in file without procedure main reports real error, not synthetic stub
    let bad_nomain = Temp::with(
        "bad_nomain.rc",
        "u32 x\nprocedure foo\n  if x == 0 then\n    skip\n",
    );
    let r = recant(&["doc", bad_nomain.path().to_str().expect("utf8")]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    assert!(!r.err.contains("found `procedure`"), "{r:?}");
    assert!(!r.err.contains(":5:1:"), "{r:?}");

    // Error handling: missing path -> Exit::Io
    let missing = Temp::new("no_such_doc.rc");
    let r = recant(&["doc", missing.path().to_str().expect("utf8")]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");

    // Error handling: invalid format -> Exit::Usage
    let r = recant(&["doc", fp, "--format", "pdf"]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    assert!(r.err.contains("unknown format `pdf`"), "{r:?}");

    // Error handling: invalid Recant syntax -> Exit::Diagnostics
    let bad = Temp::with("bad_doc.rc", "procedure main\n  x += \n");
    let r = recant(&["doc", bad.path().to_str().expect("utf8")]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    assert!(!r.err.is_empty(), "{r:?}");

    // Error handling: empty directory -> Exit::Usage
    let empty_dir = Temp::new("doc-empty-dir");
    fs::create_dir_all(empty_dir.path()).expect("mkdir");
    let r = recant(&["doc", empty_dir.path().to_str().expect("utf8")]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    let _ = fs::remove_dir_all(empty_dir.path());
}
