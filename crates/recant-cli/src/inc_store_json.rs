#![doc = "JSON encoding and strict validation for `.recant/store` records and `--trace-phases` telemetry."]

use crate::bench::baseline_json::{Json, parse};
use crate::inc_store_hash::{DepList, STORE_VERSION};
use crate::sarif::{Region, SarifResult};
use recant_syntax::render::string;
use std::path::PathBuf;

const DEPS_SCHEMA: &str = "recant.store.deps.v1";
const CHECK_SCHEMA: &str = "recant.store.check.v1";
const CHECK_BATCH_SCHEMA: &str = "recant.store.check_batch.v1";
const LINT_SCHEMA: &str = "recant.store.lint.v1";
const TEST_SCHEMA: &str = "recant.store.test.v1";
const PASS_SCHEMA: &str = "recant.store.pass.v1";
const TRACE_SCHEMA: &str = "recant.trace.v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CheckSingleRecord {
    pub(crate) digest: String,
    pub(crate) exit: u8,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) meter_work: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CheckBatchRecord {
    pub(crate) digest: String,
    pub(crate) ok: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) json_item: String,
    pub(crate) sarif_results: Vec<SarifResult>,
    pub(crate) meter_work: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedLintItem {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) col: u32,
    pub(crate) end_line: u32,
    pub(crate) end_col: u32,
    pub(crate) code: String,
    pub(crate) message: String,
    pub(crate) suggestion: String,
    pub(crate) fixable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LintFileRecord {
    pub(crate) digest: String,
    pub(crate) ok: bool,
    pub(crate) stderr: String,
    pub(crate) items: Vec<CachedLintItem>,
    pub(crate) meter_work: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TestFileRecord {
    pub(crate) digest: String,
    pub(crate) passed: bool,
    pub(crate) library: bool,
    pub(crate) check_ok: bool,
    pub(crate) vectors_total: usize,
    pub(crate) vectors_passed: usize,
    pub(crate) errors: Vec<String>,
    pub(crate) human: String,
    pub(crate) json: String,
    pub(crate) stderr: String,
    pub(crate) sarif_results: Vec<SarifResult>,
    pub(crate) meter_work: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PassRecord {
    pub(crate) digest: String,
    pub(crate) library: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhaseTrace {
    pub(crate) command: &'static str,
    pub(crate) target: String,
    pub(crate) lex_us: u64,
    pub(crate) parse_us: u64,
    pub(crate) check_us: u64,
    pub(crate) mir_us: u64,
    pub(crate) total_us: u64,
    pub(crate) cache_hit: bool,
}

pub(crate) fn encode_trace(t: &PhaseTrace) -> String {
    format!(
        "{{\"schema\":{},\"command\":{},\"target\":{},\"lex_us\":{},\"parse_us\":{},\"check_us\":{},\"mir_us\":{},\"total_us\":{},\"cache_hit\":{}}}",
        string(TRACE_SCHEMA),
        string(t.command),
        string(&t.target),
        t.lex_us,
        t.parse_us,
        t.check_us,
        t.mir_us,
        t.total_us,
        t.cache_hit
    )
}

fn encode_paths(paths: &[PathBuf]) -> Option<String> {
    let mut out = String::from("[");
    for (i, p) in paths.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&string(p.to_str()?));
    }
    out.push(']');
    Some(out)
}

fn encode_links(links: &[(PathBuf, PathBuf)]) -> Option<String> {
    let mut out = String::from("[");
    for (i, (logical, canonical)) in links.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        out.push_str(&string(logical.to_str()?));
        out.push(',');
        out.push_str(&string(canonical.to_str()?));
        out.push(']');
    }
    out.push(']');
    Some(out)
}

fn decode_links(v: &Json) -> Option<Vec<(PathBuf, PathBuf)>> {
    v.as_arr()?
        .iter()
        .map(|pair| {
            let arr = pair.as_arr()?;
            if arr.len() != 2 {
                return None;
            }
            Some((PathBuf::from(arr[0].str()?), PathBuf::from(arr[1].str()?)))
        })
        .collect()
}

fn encode_strings(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, s) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&string(s));
    }
    out.push(']');
    out
}

fn decode_paths(v: &Json) -> Option<Vec<PathBuf>> {
    v.as_arr()?
        .iter()
        .map(|item| item.str().map(PathBuf::from))
        .collect()
}

fn decode_strings(v: &Json) -> Option<Vec<String>> {
    v.as_arr()?
        .iter()
        .map(|item| item.str().map(str::to_owned))
        .collect()
}

fn check_header(doc: &Json, schema: &str) -> Option<()> {
    if doc.get("schema")?.str()? != schema {
        return None;
    }
    let ver = u32::try_from(doc.get("version")?.u64()?).ok()?;
    (ver == STORE_VERSION).then_some(())
}

fn law_static(s: &str) -> Option<&'static str> {
    match s {
        "L1" => Some("L1"),
        "L2" => Some("L2"),
        "L3" => Some("L3"),
        "L4" => Some("L4"),
        "L5" => Some("L5"),
        "L6" => Some("L6"),
        "L7" => Some("L7"),
        "L8" => Some("L8"),
        "L9" => Some("L9"),
        "L10" => Some("L10"),
        "L11" => Some("L11"),
        "L12" => Some("L12"),
        _ => None,
    }
}

fn level_static(s: &str) -> Option<&'static str> {
    match s {
        "error" => Some("error"),
        "warning" => Some("warning"),
        "note" => Some("note"),
        _ => None,
    }
}

fn encode_sarif_list(items: &[SarifResult]) -> String {
    let mut out = String::from("[");
    for (i, r) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let region = match r.region {
            Some(reg) => format!(
                "[{},{},{},{}]",
                reg.start_line, reg.start_column, reg.end_line, reg.end_column
            ),
            None => "null".to_owned(),
        };
        let laws: Vec<String> = r.laws.iter().map(|l| (*l).to_owned()).collect();
        let hint = r.hint.as_deref().map_or_else(|| "null".to_owned(), string);
        out.push_str(&format!(
            "{{\"rule_id\":{},\"level\":{},\"message\":{},\"uri\":{},\"region\":{region},\"laws\":{},\"hint\":{hint}}}",
            string(&r.rule_id),
            string(r.level),
            string(&r.message),
            string(&r.uri),
            encode_strings(&laws),
        ));
    }
    out.push(']');
    out
}

fn decode_sarif_list(v: &Json) -> Option<Vec<SarifResult>> {
    let mut out = Vec::new();
    for item in v.as_arr()? {
        let region = match item.get("region")? {
            Json::Null => None,
            Json::Arr(a) if a.len() == 4 => Some(Region {
                start_line: u32::try_from(a[0].u64()?).ok()?,
                start_column: u32::try_from(a[1].u64()?).ok()?,
                end_line: u32::try_from(a[2].u64()?).ok()?,
                end_column: u32::try_from(a[3].u64()?).ok()?,
            }),
            _ => return None,
        };
        let laws: Option<Vec<&'static str>> = item
            .get("laws")?
            .as_arr()?
            .iter()
            .map(|l| l.str().and_then(law_static))
            .collect();
        let hint = match item.get("hint")? {
            Json::Null => None,
            Json::Str(s) => Some(s.clone()),
            _ => return None,
        };
        out.push(SarifResult {
            rule_id: item.get("rule_id")?.str()?.to_owned(),
            level: level_static(item.get("level")?.str()?)?,
            message: item.get("message")?.str()?.to_owned(),
            uri: item.get("uri")?.str()?.to_owned(),
            region,
            laws: laws?,
            hint,
        });
    }
    Some(out)
}

pub(crate) fn encode_deps(deps: &DepList) -> Option<String> {
    Some(format!(
        "{{\"schema\":{},\"version\":{},\"imports\":{},\"manifests\":{},\"absent_manifests\":{},\"absent_files\":{},\"extra_files\":{},\"links\":{}}}\n",
        string(DEPS_SCHEMA),
        STORE_VERSION,
        encode_paths(&deps.imports)?,
        encode_paths(&deps.manifests)?,
        encode_paths(&deps.absent_manifests)?,
        encode_paths(&deps.absent_files)?,
        encode_paths(&deps.extra_files)?,
        encode_links(&deps.links)?,
    ))
}

pub(crate) fn decode_deps(text: &str) -> Option<DepList> {
    let doc = parse(text).ok()?;
    check_header(&doc, DEPS_SCHEMA)?;
    Some(DepList {
        imports: decode_paths(doc.get("imports")?)?,
        manifests: decode_paths(doc.get("manifests")?)?,
        absent_manifests: decode_paths(doc.get("absent_manifests")?)?,
        absent_files: decode_paths(doc.get("absent_files")?)?,
        extra_files: decode_paths(doc.get("extra_files")?)?,
        links: decode_links(doc.get("links")?)?,
    })
}

pub(crate) fn encode_check_single(r: &CheckSingleRecord) -> String {
    format!(
        "{{\"schema\":{},\"version\":{},\"digest\":{},\"exit\":{},\"stdout\":{},\"stderr\":{},\"meter_work\":{}}}\n",
        string(CHECK_SCHEMA),
        STORE_VERSION,
        string(&r.digest),
        r.exit,
        string(&r.stdout),
        string(&r.stderr),
        string(&r.meter_work),
    )
}

pub(crate) fn decode_check_single(text: &str, expected: &str) -> Option<CheckSingleRecord> {
    let doc = parse(text).ok()?;
    check_header(&doc, CHECK_SCHEMA)?;
    let digest = doc.get("digest")?.str()?.to_owned();
    if digest != expected {
        return None;
    }
    Some(CheckSingleRecord {
        digest,
        exit: u8::try_from(doc.get("exit")?.u64()?).ok()?,
        stdout: doc.get("stdout")?.str()?.to_owned(),
        stderr: doc.get("stderr")?.str()?.to_owned(),
        meter_work: doc.get("meter_work")?.str()?.to_owned(),
    })
}

pub(crate) fn encode_check_batch(r: &CheckBatchRecord) -> String {
    format!(
        "{{\"schema\":{},\"version\":{},\"digest\":{},\"ok\":{},\"stdout\":{},\"stderr\":{},\"json_item\":{},\"sarif_results\":{},\"meter_work\":{}}}\n",
        string(CHECK_BATCH_SCHEMA),
        STORE_VERSION,
        string(&r.digest),
        r.ok,
        string(&r.stdout),
        string(&r.stderr),
        string(&r.json_item),
        encode_sarif_list(&r.sarif_results),
        string(&r.meter_work),
    )
}

pub(crate) fn decode_check_batch(text: &str, expected: &str) -> Option<CheckBatchRecord> {
    let doc = parse(text).ok()?;
    check_header(&doc, CHECK_BATCH_SCHEMA)?;
    let digest = doc.get("digest")?.str()?.to_owned();
    if digest != expected {
        return None;
    }
    Some(CheckBatchRecord {
        digest,
        ok: doc.get("ok")?.as_bool()?,
        stdout: doc.get("stdout")?.str()?.to_owned(),
        stderr: doc.get("stderr")?.str()?.to_owned(),
        json_item: doc.get("json_item")?.str()?.to_owned(),
        sarif_results: decode_sarif_list(doc.get("sarif_results")?)?,
        meter_work: doc.get("meter_work")?.str()?.to_owned(),
    })
}

pub(crate) fn encode_lint(r: &LintFileRecord) -> String {
    let mut items = String::from("[");
    for (i, it) in r.items.iter().enumerate() {
        if i > 0 {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"file\":{},\"line\":{},\"col\":{},\"end_line\":{},\"end_col\":{},\"code\":{},\"message\":{},\"suggestion\":{},\"fixable\":{}}}",
            string(&it.file),
            it.line,
            it.col,
            it.end_line,
            it.end_col,
            string(&it.code),
            string(&it.message),
            string(&it.suggestion),
            it.fixable,
        ));
    }
    items.push(']');
    format!(
        "{{\"schema\":{},\"version\":{},\"digest\":{},\"ok\":{},\"stderr\":{},\"items\":{items},\"meter_work\":{}}}\n",
        string(LINT_SCHEMA),
        STORE_VERSION,
        string(&r.digest),
        r.ok,
        string(&r.stderr),
        string(&r.meter_work),
    )
}

pub(crate) fn decode_lint(text: &str, expected: &str) -> Option<LintFileRecord> {
    let doc = parse(text).ok()?;
    check_header(&doc, LINT_SCHEMA)?;
    let digest = doc.get("digest")?.str()?.to_owned();
    if digest != expected {
        return None;
    }
    let mut items = Vec::new();
    for it in doc.get("items")?.as_arr()? {
        let code = it.get("code")?.str()?.to_owned();
        crate::lint::Rule::parse(&code)?;
        items.push(CachedLintItem {
            file: it.get("file")?.str()?.to_owned(),
            line: u32::try_from(it.get("line")?.u64()?).ok()?,
            col: u32::try_from(it.get("col")?.u64()?).ok()?,
            end_line: u32::try_from(it.get("end_line")?.u64()?).ok()?,
            end_col: u32::try_from(it.get("end_col")?.u64()?).ok()?,
            code,
            message: it.get("message")?.str()?.to_owned(),
            suggestion: it.get("suggestion")?.str()?.to_owned(),
            fixable: it.get("fixable")?.as_bool()?,
        });
    }
    Some(LintFileRecord {
        digest,
        ok: doc.get("ok")?.as_bool()?,
        stderr: doc.get("stderr")?.str()?.to_owned(),
        items,
        meter_work: doc.get("meter_work")?.str()?.to_owned(),
    })
}

pub(crate) fn encode_test(r: &TestFileRecord) -> String {
    format!(
        "{{\"schema\":{},\"version\":{},\"digest\":{},\"passed\":{},\"library\":{},\"check_ok\":{},\"vectors_total\":{},\"vectors_passed\":{},\"errors\":{},\"human\":{},\"json\":{},\"stderr\":{},\"sarif_results\":{},\"meter_work\":{}}}\n",
        string(TEST_SCHEMA),
        STORE_VERSION,
        string(&r.digest),
        r.passed,
        r.library,
        r.check_ok,
        r.vectors_total,
        r.vectors_passed,
        encode_strings(&r.errors),
        string(&r.human),
        string(&r.json),
        string(&r.stderr),
        encode_sarif_list(&r.sarif_results),
        string(&r.meter_work),
    )
}

pub(crate) fn decode_test(text: &str, expected: &str) -> Option<TestFileRecord> {
    let doc = parse(text).ok()?;
    check_header(&doc, TEST_SCHEMA)?;
    let digest = doc.get("digest")?.str()?.to_owned();
    if digest != expected {
        return None;
    }
    Some(TestFileRecord {
        digest,
        passed: doc.get("passed")?.as_bool()?,
        library: doc.get("library")?.as_bool()?,
        check_ok: doc.get("check_ok")?.as_bool()?,
        vectors_total: usize::try_from(doc.get("vectors_total")?.u64()?).ok()?,
        vectors_passed: usize::try_from(doc.get("vectors_passed")?.u64()?).ok()?,
        errors: decode_strings(doc.get("errors")?)?,
        human: doc.get("human")?.str()?.to_owned(),
        json: doc.get("json")?.str()?.to_owned(),
        stderr: doc.get("stderr")?.str()?.to_owned(),
        sarif_results: decode_sarif_list(doc.get("sarif_results")?)?,
        meter_work: doc.get("meter_work")?.str()?.to_owned(),
    })
}

pub(crate) fn encode_pass(r: &PassRecord) -> String {
    format!(
        "{{\"schema\":{},\"version\":{},\"digest\":{},\"library\":{}}}\n",
        string(PASS_SCHEMA),
        STORE_VERSION,
        string(&r.digest),
        r.library,
    )
}

pub(crate) fn decode_pass(text: &str, expected: &str) -> Option<PassRecord> {
    let doc = parse(text).ok()?;
    check_header(&doc, PASS_SCHEMA)?;
    let digest = doc.get("digest")?.str()?.to_owned();
    if digest != expected {
        return None;
    }
    Some(PassRecord {
        digest,
        library: doc.get("library")?.as_bool()?,
    })
}
