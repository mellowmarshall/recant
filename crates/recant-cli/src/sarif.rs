//! SARIF 2.1.0 diagnostic export (`--format sarif`) for `recant check` and
//! `recant test`.

use crate::check_gate::Budgets;
use crate::check_prove::Proofs;
use crate::energy_notes::Note;
use crate::test_runner::FileResult;
use recant_ast::diag::{CODES, Code, CodeInfo, Diagnostic};
use recant_ast::span::{Lines, Span};
use recant_syntax::laws::{laws_of, strings};
use recant_syntax::render::string;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const TOOL_INFO_URI: &str = "https://github.com/mellowmarshall/recant";
const PROOF_RULE_ID: &str = "R-PROOF-001";
const TEST_RULE_ID: &str = "R-TEST-001";

/// Output format for `recant check` and `recant test`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputFormat {
    /// Human-readable text output.
    #[default]
    Human,
    /// Native Recant JSON output.
    Json,
    /// SARIF 2.1.0 diagnostic report.
    Sarif,
}

impl OutputFormat {
    /// Parse `--json` and `--format` flags, rejecting conflicting combinations.
    pub fn parse(json: bool, format: Option<&str>) -> Result<Self, String> {
        match (json, format) {
            (true, Some(f)) => Err(format!("`--json` and `--format {f}` cannot be combined")),
            (true, None) | (false, Some("json")) => Ok(Self::Json),
            (false, None) | (false, Some("human")) => Ok(Self::Human),
            (false, Some("sarif")) => Ok(Self::Sarif),
            (false, Some(f)) => Err(format!("unknown format `{f}`: human, json or sarif")),
        }
    }
}

/// 1-based source region for SARIF `physicalLocation.region`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// 1-based start line.
    pub start_line: u32,
    /// 1-based start column.
    pub start_column: u32,
    /// 1-based end line.
    pub end_line: u32,
    /// 1-based exclusive end column.
    pub end_column: u32,
}

impl Region {
    /// Compute a 1-based SARIF region from a byte [`Span`] and [`Lines`] index.
    pub fn from_span(lines: &Lines<'_>, span: Span) -> Self {
        let (s, e) = (lines.pos(span.start), lines.pos(span.end.max(span.start)));
        let (start_line, start_column) = (s.line.max(1), s.col.max(1));
        let end_line = e.line.max(start_line);
        let end_column = if end_line == start_line {
            e.col.max(start_column)
        } else {
            e.col.max(1)
        };
        Self {
            start_line,
            start_column,
            end_line,
            end_column,
        }
    }

    /// Region covering a single 1-based line.
    pub fn line(line: u32, end_column: u32) -> Self {
        let l = line.max(1);
        Self {
            start_line: l,
            start_column: 1,
            end_line: l,
            end_column: end_column.max(1),
        }
    }
}

/// One normalized SARIF diagnostic result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SarifResult {
    /// Rule identifier (`R-LEX-*`, `R-SYN-*`, `R-WF-*`, `R-CHG-*`, `R-SEC-*`, `R-NRG-*`, etc.).
    pub rule_id: String,
    /// SARIF level (`error`, `warning`, or `note`).
    pub level: &'static str,
    /// Diagnostic message text.
    pub message: String,
    /// Relative or normalized artifact URI; empty when not tied to a file.
    pub uri: String,
    /// 1-based source region when located in a file.
    pub region: Option<Region>,
    /// Associated Recant Law identifiers (`L1`–`L12`).
    pub laws: Vec<&'static str>,
    /// Optional fix hint.
    pub hint: Option<String>,
}

/// Convert `recant-syntax` diagnostics into SARIF results.
pub fn from_diagnostics(file: &str, src: &str, ds: &[Diagnostic]) -> Vec<SarifResult> {
    let (lines, uri) = (Lines::new(src), normalize_uri(file));
    ds.iter()
        .map(|d| {
            from_code(
                d.code,
                true,
                d.message.clone(),
                &uri,
                Region::from_span(&lines, d.span),
            )
        })
        .collect()
}

/// Convert energy/budget [`Note`]s into SARIF results.
pub fn from_notes(file: &str, src: Option<&str>, notes: &[Note]) -> Vec<SarifResult> {
    let (lines, uri) = (src.map(Lines::new), normalize_uri(file));
    notes
        .iter()
        .map(|n| {
            let reg = match (&lines, n.span, n.line) {
                (Some(l), Some(span), _) => Region::from_span(l, span),
                (_, _, Some(line)) => Region::line(line, 1),
                _ => Region::line(1, 1),
            };
            from_code(n.code, n.error, n.message.clone(), &uri, reg)
        })
        .collect()
}

fn from_code(code: Code, is_error: bool, message: String, uri: &str, reg: Region) -> SarifResult {
    SarifResult {
        rule_id: code.id(),
        level: level_of(code, is_error),
        message,
        uri: uri.to_string(),
        region: Some(reg),
        laws: laws_of(code),
        hint: Some(code.hint().into()),
    }
}

/// Convert failed contract proof verdicts into SARIF results.
pub fn from_proofs(file: &str, proofs: &Proofs) -> Vec<SarifResult> {
    let uri = normalize_uri(file);
    let mut out = Vec::new();
    let mut push = |message: String, hint: &str| {
        out.push(SarifResult {
            rule_id: PROOF_RULE_ID.into(),
            level: "error",
            message,
            uri: uri.clone(),
            region: Some(Region::line(1, 1)),
            laws: vec!["L3", "L10"],
            hint: Some(hint.into()),
        });
    };
    if let Some(err) = &proofs.error {
        push(
            format!("contract proof failed: {err}"),
            "provide the pinned Z3 solver via RECANT_TOOLS and check contracts",
        );
    }
    for r in proofs.results.iter().filter(|r| r.outcome != "proved") {
        let detail = r.detail.clone().or_else(|| {
            r.counterexample
                .as_ref()
                .map(|c| c.human().trim().to_owned())
        });
        let d = detail.map_or(String::new(), |d| format!(": {d}"));
        push(
            format!("procedure `{}` contract {}{d}", r.procedure, r.outcome),
            "fix the procedure implementation or strengthen its requires/ensures clauses",
        );
    }
    out
}

/// Build a SARIF result for a `recant test` vector or discovery failure.
pub fn test_failure(
    file: Option<&str>,
    line: Option<u32>,
    end_column: Option<u32>,
    message: String,
) -> SarifResult {
    SarifResult {
        rule_id: TEST_RULE_ID.into(),
        level: "error",
        message,
        uri: file.map(normalize_uri).unwrap_or_default(),
        region: file.map(|_| Region::line(line.unwrap_or(1), end_column.unwrap_or(1))),
        laws: vec!["L1"],
        hint: Some("verify forward and backward run vectors match program behavior".into()),
    }
}

pub(crate) fn report_check(
    file: &str,
    src: &str,
    ds: &[Diagnostic],
    proofs: Option<&Proofs>,
    budgets: Option<&Budgets>,
) -> String {
    render(&check_results(file, src, ds, proofs, budgets))
}

pub(crate) fn check_results(
    file: &str,
    src: &str,
    ds: &[Diagnostic],
    proofs: Option<&Proofs>,
    budgets: Option<&Budgets>,
) -> Vec<SarifResult> {
    let mut results = from_diagnostics(file, src, ds);
    if let Some(p) = proofs {
        results.extend(from_proofs(file, p));
    }
    if let Some(b) = budgets {
        results.extend(from_notes(file, Some(src), &b.refusals));
    }
    results
}

pub(crate) fn report_test(files: &[FileResult], errors: &[String]) -> String {
    let mut results: Vec<SarifResult> = errors
        .iter()
        .map(|e| test_failure(None, None, None, e.clone()))
        .collect();
    for f in files {
        if let Some(cached) = &f.cached {
            results.extend(cached.sarif_results.iter().cloned());
            continue;
        }
        results.extend(f.sarif_results.iter().cloned());
        if let Some(p) = &f.proofs {
            results.extend(from_proofs(&f.path, p));
        }
        if let Some(b) = &f.budgets {
            results.extend(from_notes(&f.path, f.source.as_deref(), &b.refusals));
        }
    }
    render(&results)
}

/// Render a complete SARIF 2.1.0 document JSON string.
pub fn render(results: &[SarifResult]) -> String {
    let mut rules: Vec<String> = CODES.iter().map(code_rule_json).collect();
    for (id, name, desc, hint, laws) in [
        (
            PROOF_RULE_ID,
            "contract-proof",
            "A procedure contract proof could not be discharged by Z3",
            "provide the pinned Z3 solver via RECANT_TOOLS and ensure requires/ensures clauses hold",
            &["L3", "L10"][..],
        ),
        (
            TEST_RULE_ID,
            "test-vector",
            "A Recant test vector or test discovery step failed",
            "verify that each // run: vector matches forward and backward execution",
            &["L1"][..],
        ),
    ] {
        if results.iter().any(|r| r.rule_id == id) {
            rules.push(extra_rule_json(id, name, desc, hint, laws));
        }
    }
    let rendered: Vec<String> = results.iter().map(result_json).collect();
    render_document(&rules, &rendered)
}

pub(crate) fn render_document(rules: &[String], rendered: &[String]) -> String {
    format!(
        "{{\"$schema\":{},\"version\":\"2.1.0\",\"runs\":[{{\"tool\":{{\"driver\":{{\"name\":\"recant\",\"version\":{},\"informationUri\":{},\"rules\":[{}]}}}},\"results\":[{}]}}]}}\n",
        string(SARIF_SCHEMA),
        string(env!("CARGO_PKG_VERSION")),
        string(TOOL_INFO_URI),
        rules.join(","),
        rendered.join(",")
    )
}

fn level_of(code: Code, is_error: bool) -> &'static str {
    if !is_error || code == Code::StatementEvents {
        "note"
    } else {
        "error"
    }
}

fn code_rule_json(info: &CodeInfo) -> String {
    let (id, laws) = (info.code.id(), laws_of(info.code));
    let full = if info.rule.is_empty() {
        info.meaning.to_string()
    } else {
        format!("{} (core rule: {})", info.meaning, info.rule)
    };
    let level = level_of(info.code, info.code != Code::StatementEvents);
    let (h, l) = (string(info.code.hint()), strings(&laws));
    format!(
        "{{\"id\":{},\"name\":{},\"shortDescription\":{{\"text\":{}}},\"fullDescription\":{{\"text\":{}}},\"help\":{{\"text\":{h}}},\"defaultConfiguration\":{{\"level\":{}}},\"properties\":{{\"family\":{},\"tags\":{l},\"laws\":{l},\"hint\":{h}}}}}",
        string(&id),
        string(info.name),
        string(info.meaning),
        string(&full),
        string(level),
        string(info.kind.title())
    )
}

fn extra_rule_json(id: &str, name: &str, desc: &str, hint: &str, laws: &[&str]) -> String {
    let (d, h, l) = (string(desc), string(hint), strings(laws));
    format!(
        "{{\"id\":{},\"name\":{},\"shortDescription\":{{\"text\":{d}}},\"fullDescription\":{{\"text\":{d}}},\"help\":{{\"text\":{h}}},\"defaultConfiguration\":{{\"level\":\"error\"}},\"properties\":{{\"tags\":{l},\"laws\":{l},\"hint\":{h}}}}}",
        string(id),
        string(name)
    )
}

fn result_json(r: &SarifResult) -> String {
    let locations = if r.uri.is_empty() {
        String::new()
    } else {
        let reg = r.region.unwrap_or_else(|| Region::line(1, 1));
        format!(
            ",\"locations\":[{{\"physicalLocation\":{{\"artifactLocation\":{{\"uri\":{}}},\"region\":{{\"startLine\":{},\"startColumn\":{},\"endLine\":{},\"endColumn\":{}}}}}}}]",
            string(&r.uri),
            reg.start_line,
            reg.start_column,
            reg.end_line,
            reg.end_column
        )
    };
    let hint = r
        .hint
        .as_deref()
        .map_or(String::new(), |h| format!(",\"hint\":{}", string(h)));
    format!(
        "{{\"ruleId\":{},\"level\":{},\"message\":{{\"text\":{}}}{locations},\"properties\":{{\"laws\":{}{hint}}}}}",
        string(&r.rule_id),
        string(r.level),
        string(&r.message),
        strings(&r.laws)
    )
}

/// Normalize a file path into a relative or normalized SARIF `artifactLocation.uri`.
pub fn normalize_uri(raw: &str) -> String {
    let lex = lexical_clean(Path::new(raw));
    if !lex.is_absolute() && !matches!(lex.components().next(), Some(Component::ParentDir)) {
        return path_to_uri(&lex);
    }
    let cwd = std::env::current_dir().ok().map(|p| lexical_clean(&p));
    let abs = match (&cwd, lex.is_absolute()) {
        (_, true) => lex,
        (Some(base), false) => lexical_clean(&base.join(&lex)),
        (None, false) => return path_to_uri(&lex),
    };
    let root = find_workspace_root(&abs);
    let rel = cwd
        .as_ref()
        .and_then(|b| abs.strip_prefix(b).ok())
        .or_else(|| root.as_ref().and_then(|r| abs.strip_prefix(r).ok()));
    match rel {
        Some(r) => path_to_uri(r),
        None => {
            let s = path_to_uri(&abs);
            if s.starts_with('/') {
                format!("file://{s}")
            } else {
                s
            }
        }
    }
}

fn path_to_uri(path: &Path) -> String {
    let mut out = String::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push_str(&encode_segment(&p.as_os_str().to_string_lossy())),
            Component::RootDir => out.push('/'),
            Component::CurDir => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push('.');
            }
            Component::ParentDir => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push_str("..");
            }
            Component::Normal(s) => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push_str(&encode_segment(&s.to_string_lossy()));
            }
        }
    }
    out
}

fn encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        let ok = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
            );
        if ok {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(comp.as_os_str()),
            },
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn find_workspace_root(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent()?;
    while !cur.join("Cargo.lock").is_file() && !cur.join(".git").exists() {
        cur = cur.parent()?;
    }
    Some(cur.to_path_buf())
}
