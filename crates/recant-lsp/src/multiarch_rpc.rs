#![doc = "Custom JSON-RPC telemetry requests (`recant/archCostReport` and `recant/chargeAudit`)."]

use crate::analysis::Analysis;
use crate::energy::Energy;
use crate::energy_multiarch::{AggregatedProc, aggregate_proc_reports};
use crate::handlers::{Fault, INVALID_PARAMS};
use crate::json::{Json, number, object, string};
use crate::multiarch_json::{
    encode_charge_site, encode_op_ratios, encode_proc_charge, encode_proc_cost, encode_projection,
    encode_provenance, encode_ranking, encode_site, opt_str, opt_usize,
};
use recant_mir::charge_audit::ChargeSite;
use recant_mir::cost_report::ProcCostReport;
use std::collections::BTreeMap;

pub(crate) const ARCH_COST_REPORT: &str = "recant/archCostReport";
pub(crate) const CHARGE_AUDIT: &str = "recant/chargeAudit";
pub(crate) const ARCH_COST_REPORT_SCHEMA: &str = "recant.lsp.arch_cost_report.v1";
pub(crate) const CHARGE_AUDIT_SCHEMA: &str = "recant.lsp.charge_audit.v1";

pub(crate) const DOC_NOT_OPEN: Fault = Fault(-32001, "Document is not open");
const DOC_UNAVAILABLE: Fault = Fault(-32003, "Document failed parse, check, or lowering to R-MIR");
const UNKNOWN_PROCEDURE: Fault = Fault(-32602, "Unknown procedure");

pub(crate) fn capability() -> Json {
    object([(
        "recant",
        object([
            ("archCostReport", Json::Bool(true)),
            ("chargeAudit", Json::Bool(true)),
            ("spatialTopology", Json::Bool(true)),
        ]),
    )])
}

pub(crate) fn extract_uri(params: &Json) -> Result<&str, Fault> {
    let Json::Object(fields) = params else {
        return Err(INVALID_PARAMS);
    };
    let from_doc = match fields.get("textDocument") {
        Some(Json::Object(doc)) => match doc.get("uri").and_then(Json::str) {
            Some(uri) => Some(uri),
            None => return Err(INVALID_PARAMS),
        },
        Some(_) => return Err(INVALID_PARAMS),
        None => None,
    };
    let from_top = match fields.get("uri") {
        Some(Json::String(uri)) => Some(uri.as_str()),
        Some(_) => return Err(INVALID_PARAMS),
        None => None,
    };
    let uri = match (from_doc, from_top) {
        (Some(doc_uri), Some(top_uri)) if doc_uri != top_uri => return Err(INVALID_PARAMS),
        (Some(doc_uri), _) => doc_uri,
        (None, Some(top_uri)) => top_uri,
        (None, None) => return Err(INVALID_PARAMS),
    };
    if !crate::document_links::valid_uri(uri) {
        return Err(INVALID_PARAMS);
    }
    Ok(uri)
}

fn extract_procedure(params: &Json) -> Result<Option<&str>, Fault> {
    let Json::Object(fields) = params else {
        return Err(INVALID_PARAMS);
    };
    match fields.get("procedure") {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(name)) if !name.is_empty() => Ok(Some(name.as_str())),
        Some(_) => Err(INVALID_PARAMS),
    }
}

fn analyzed_energy<'a>(
    analyses: &'a BTreeMap<String, Analysis>,
    uri: &str,
) -> Result<&'a Energy, Fault> {
    let doc = analyses.get(uri).ok_or(DOC_NOT_OPEN)?;
    doc.energy.as_ref().ok_or(DOC_UNAVAILABLE)
}

pub(crate) fn arch_cost_report(
    analyses: &BTreeMap<String, Analysis>,
    params: &Json,
) -> Result<Json, Fault> {
    let uri = extract_uri(params)?;
    let filter = extract_procedure(params)?;
    let energy = analyzed_energy(analyses, uri)?;
    let report = energy.cost_report();
    let audit = energy.charge_audit();

    let all_procs: Vec<&ProcCostReport> =
        std::iter::once(&report.main).chain(&report.procs).collect();
    let selected: Vec<&ProcCostReport> = match filter {
        Some(name) => {
            let found: Vec<&ProcCostReport> = all_procs
                .into_iter()
                .filter(|proc| proc.name == name || energy.origin_of(&proc.name) == name)
                .collect();
            if found.is_empty() {
                return Err(UNKNOWN_PROCEDURE);
            }
            found
        }
        None => all_procs,
    };

    let (architectures, ranking) = match filter {
        Some(_) => match aggregate_proc_reports(&selected) {
            Some(AggregatedProc::Bounded {
                projections,
                ranking,
                ..
            }) => (
                Json::Array(projections.iter().map(encode_projection).collect()),
                encode_ranking(&ranking),
            ),
            _ => (Json::Array(Vec::new()), Json::Array(Vec::new())),
        },
        None => match aggregate_proc_reports(&[&report.main]) {
            Some(AggregatedProc::Bounded {
                projections,
                ranking,
                ..
            }) => (
                Json::Array(projections.iter().map(encode_projection).collect()),
                encode_ranking(&ranking),
            ),
            _ => (Json::Array(Vec::new()), Json::Array(Vec::new())),
        },
    };

    let procedures = selected
        .iter()
        .map(|proc| encode_proc_cost(energy, proc))
        .collect();

    Ok(object([
        ("schema", string(ARCH_COST_REPORT_SCHEMA)),
        ("uri", string(uri)),
        ("module_name", string(&report.module_name)),
        ("procedure", opt_str(filter)),
        ("var_count", number(report.var_count)),
        ("proc_count", number(report.proc_count)),
        ("wf_valid", Json::Bool(report.wf_valid)),
        ("main_bounded", Json::Bool(report.main_bounded())),
        ("all_bounded", Json::Bool(report.all_bounded())),
        (
            "charge_classification",
            string(audit.classification.as_str()),
        ),
        ("provenance", encode_provenance(&report.provenance)),
        ("ranking_rule", string(report.ranking_rule)),
        ("architectures", architectures),
        ("ranking", ranking),
        ("procedures", Json::Array(procedures)),
    ]))
}

pub(crate) fn charge_audit(
    analyses: &BTreeMap<String, Analysis>,
    params: &Json,
) -> Result<Json, Fault> {
    let uri = extract_uri(params)?;
    let energy = analyzed_energy(analyses, uri)?;
    let audit = energy.charge_audit();

    let burn_sites: Vec<Json> = audit
        .burn_sites()
        .map(|site| encode_charge_site(energy, site))
        .collect();
    let park_sites: Vec<Json> = audit
        .park_sites()
        .map(|site| encode_charge_site(energy, site))
        .collect();
    let wake_sites: Vec<Json> = audit
        .wake_sites()
        .map(|site| encode_charge_site(energy, site))
        .collect();

    let mut sites_by_proc: BTreeMap<Option<usize>, Vec<&ChargeSite>> = BTreeMap::new();
    for site in &audit.sites {
        sites_by_proc.entry(site.proc_index).or_default().push(site);
    }

    let procedures = std::iter::once(&audit.main)
        .chain(&audit.procs)
        .map(|proc| {
            let proc_sites = sites_by_proc
                .get(&proc.proc_index)
                .map_or(&[][..], Vec::as_slice);
            encode_proc_charge(energy, proc, proc_sites)
        })
        .collect();

    let wf_violations = audit
        .wf_violations
        .iter()
        .map(|violation| {
            object([
                ("proc", string(&violation.proc)),
                ("block", opt_usize(violation.block)),
                ("message", string(&violation.message)),
            ])
        })
        .collect();

    let park_violations = audit
        .park_violations
        .iter()
        .map(|violation| {
            object([
                ("code_id", string(&violation.code_id)),
                ("code_name", string(&violation.code_name)),
                ("proc_index", opt_usize(violation.proc_index)),
                ("proc_name", string(&violation.proc_name)),
                ("site", encode_site(violation.site)),
                ("message", string(&violation.message)),
            ])
        })
        .collect();

    let inv = audit.involution;
    let involutive = inv.holds && inv.inverse_wf_valid && inv.inverse_park_valid;

    Ok(object([
        ("schema", string(CHARGE_AUDIT_SCHEMA)),
        ("uri", string(uri)),
        ("module_name", string(&audit.module_name)),
        ("var_count", number(audit.var_count)),
        ("proc_count", number(audit.proc_count)),
        ("classification", string(audit.classification.as_str())),
        (
            "classification_reason",
            string(&audit.classification_reason),
        ),
        ("sound", Json::Bool(audit.is_sound())),
        ("wf_ok", Json::Bool(audit.wf_valid)),
        ("park_sound", Json::Bool(audit.park_valid)),
        ("involutive", Json::Bool(involutive)),
        (
            "involution",
            object([
                ("holds", Json::Bool(inv.holds)),
                ("module_ir_equal", Json::Bool(inv.module_ir_equal)),
                ("module_text_equal", Json::Bool(inv.module_text_equal)),
                ("all_procs_ir_equal", Json::Bool(inv.all_procs_ir_equal)),
                ("inverse_wf_valid", Json::Bool(inv.inverse_wf_valid)),
                ("inverse_park_valid", Json::Bool(inv.inverse_park_valid)),
            ]),
        ),
        (
            "counts",
            object([
                ("burn_sites", number(burn_sites.len())),
                ("park_sites", number(park_sites.len())),
                ("wake_sites", number(wake_sites.len())),
                ("total_sites", number(audit.sites.len())),
            ]),
        ),
        ("burn_sites", Json::Array(burn_sites)),
        ("park_sites", Json::Array(park_sites)),
        ("wake_sites", Json::Array(wake_sites)),
        ("op_ratios", encode_op_ratios(&audit.op_ratios)),
        ("wf_violations", Json::Array(wf_violations)),
        ("park_violations", Json::Array(park_violations)),
        ("procedures", Json::Array(procedures)),
    ]))
}
