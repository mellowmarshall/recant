#![doc = "Private owner-only temporary workspace staging for checksum-verified GF180MCU snapshots and validated ASAP7 BSIM-CMG OSDI conversion."]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::card::{self, Converted};
use crate::gf180_r4lal::{
    DESIGN_NGSPICE_SHA256, Gf180Pdk, SM141064_NGSPICE_SHA256, SMBB000149_NGSPICE_SHA256, sha256_hex,
};

use super::R4lalV2Error;
use super::spec::{Corner, ProcessNode};

const MAX_MODEL_BYTES: u64 = 8 * 1024 * 1024;
const MIN_BSIMCMG_PARAMS: usize = 10;

#[doc = "Validated summary of converted ASAP7 BSIM-CMG 107-to-111 OSDI model cards."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asap7ModelSummary {
    #[doc = "Total converted `.model` blocks present in the staged library."]
    pub models: usize,
    #[doc = "Populated parameter count on the unique `nmos_lvt` card (excluding `type`)."]
    pub nmos_lvt_params: usize,
    #[doc = "Populated parameter count on the unique `pmos_lvt` card (excluding `type`)."]
    pub pmos_lvt_params: usize,
    #[doc = "Parameters dropped during 107-to-111 conversion because BSIM-CMG 111 does not declare them."]
    pub dropped_params: Vec<String>,
}

#[doc = "Validate a converted ASAP7 BSIM-CMG library, requiring unique populated `nmos_lvt` (`type=1`) and `pmos_lvt` (`type=-1`) cards."]
pub fn validate_asap7_converted_lib(
    converted: &Converted,
) -> Result<Asap7ModelSummary, R4lalV2Error> {
    if converted.models < 2 {
        return Err(R4lalV2Error::Pdk(
            "ASAP7 card conversion produced fewer than two models".into(),
        ));
    }

    struct ParsedModelCard {
        name: String,
        kind: String,
        params: Vec<(String, String)>,
    }

    let mut cards: Vec<ParsedModelCard> = Vec::new();
    let mut current: Option<ParsedModelCard> = None;

    for raw_line in converted.lib.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if let Some(rest) = line.strip_prefix(".model ") {
            if let Some(done) = current.take() {
                cards.push(done);
            }
            let mut toks = rest.split_whitespace();
            let Some(name) = toks.next() else {
                return Err(R4lalV2Error::Pdk("malformed .model header".into()));
            };
            let Some(kind) = toks.next() else {
                return Err(R4lalV2Error::Pdk("missing .model kind".into()));
            };
            let mut params = Vec::new();
            for tok in toks {
                if let Some((k, v)) = tok.split_once('=')
                    && !k.is_empty()
                    && !v.is_empty()
                {
                    params.push((k.to_ascii_lowercase(), v.to_string()));
                }
            }
            current = Some(ParsedModelCard {
                name: name.to_ascii_lowercase(),
                kind: kind.to_ascii_lowercase(),
                params,
            });
        } else if let Some(rest) = line.strip_prefix('+') {
            let Some(ref mut card) = current else {
                return Err(R4lalV2Error::Pdk(
                    "continuation line outside .model card".into(),
                ));
            };
            for tok in rest.split_whitespace() {
                if let Some((k, v)) = tok.split_once('=')
                    && !k.is_empty()
                    && !v.is_empty()
                {
                    card.params.push((k.to_ascii_lowercase(), v.to_string()));
                }
            }
        }
    }
    if let Some(done) = current {
        cards.push(done);
    }

    if cards.len() != converted.models {
        return Err(R4lalV2Error::Pdk(format!(
            "ASAP7 converted model count mismatch: metadata={}, parsed={}",
            converted.models,
            cards.len()
        )));
    }

    let mut nmos_params: Option<usize> = None;
    let mut pmos_params: Option<usize> = None;

    for card in &cards {
        let name = card.name.as_str();
        let kind = card.kind.as_str();
        let params = &card.params;
        if name != "nmos_lvt" && name != "pmos_lvt" {
            continue;
        }
        if kind != "bsimcmg_va" {
            return Err(R4lalV2Error::Pdk(format!(
                "ASAP7 model {name} has unexpected kind {kind}"
            )));
        }
        let expected_ty = if name == "nmos_lvt" { "1" } else { "-1" };
        let ty_vals: Vec<&str> = params
            .iter()
            .filter(|(k, _)| k == "type")
            .map(|(_, v)| v.as_str())
            .collect();
        if ty_vals.as_slice() != [expected_ty] {
            return Err(R4lalV2Error::Pdk(format!(
                "ASAP7 model {name} has invalid type record"
            )));
        }
        let non_type = params.iter().filter(|(k, _)| k != "type").count();
        if non_type < MIN_BSIMCMG_PARAMS {
            return Err(R4lalV2Error::Pdk(format!(
                "ASAP7 model {name} has too few populated parameters ({non_type})"
            )));
        }
        let slot = if name == "nmos_lvt" {
            &mut nmos_params
        } else {
            &mut pmos_params
        };
        if slot.replace(non_type).is_some() {
            return Err(R4lalV2Error::Pdk(format!(
                "duplicate ASAP7 model card {name}"
            )));
        }
    }

    let nmos_lvt_params =
        nmos_params.ok_or_else(|| R4lalV2Error::Pdk("missing usable nmos_lvt card".into()))?;
    let pmos_lvt_params =
        pmos_params.ok_or_else(|| R4lalV2Error::Pdk("missing usable pmos_lvt card".into()))?;

    Ok(Asap7ModelSummary {
        models: converted.models,
        nmos_lvt_params,
        pmos_lvt_params,
        dropped_params: converted.dropped.iter().cloned().collect(),
    })
}

#[doc = "Drop-guarded owner-only temporary workspace holding staged PDK models and transient raw outputs."]
pub(super) struct StagedWorkspace {
    dir: PathBuf,
    model_header: String,
    osdi_path: Option<PathBuf>,
}

impl StagedWorkspace {
    pub(super) fn create(
        node: ProcessNode,
        corner: Corner,
        tools_root: &Path,
    ) -> Result<Self, R4lalV2Error> {
        let dir = make_private_dir("recant-r4lal-v2")?;
        let built = match node {
            ProcessNode::Gf180mcu => stage_gf180(&dir, corner, tools_root),
            ProcessNode::Asap7 => stage_asap7(&dir, corner, tools_root),
        };
        match built {
            Ok((model_header, osdi_path)) => Ok(Self {
                dir,
                model_header,
                osdi_path,
            }),
            Err(err) => {
                let _ = fs::remove_dir_all(&dir);
                Err(err)
            }
        }
    }

    pub(super) fn model_header(&self) -> &str {
        &self.model_header
    }

    pub(super) fn osdi_path(&self) -> Option<&Path> {
        self.osdi_path.as_deref()
    }

    pub(super) fn raw_path(&self, stem: &str) -> PathBuf {
        self.dir.join(format!("{stem}.raw"))
    }
}

impl Drop for StagedWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[doc = "Symbolic model header for deterministic offline deck generation without touching host PDK files."]
pub(super) fn symbolic_model_header(node: ProcessNode, corner: Corner) -> String {
    match node {
        ProcessNode::Gf180mcu => format!(
            ".include pdk/gf180mcuD/models/ngspice/design.ngspice\n.param sw_stat_global=0 sw_stat_mismatch=0\n.lib pdk/gf180mcuD/models/ngspice/sm141064.ngspice {}\n",
            corner.gf180_lib()
        ),
        ProcessNode::Asap7 => format!(".include asap7_{}.lib\n", corner.asap7_code()),
    }
}

fn stage_gf180(
    dir: &Path,
    corner: Corner,
    tools_root: &Path,
) -> Result<(String, Option<PathBuf>), R4lalV2Error> {
    let pdk = Gf180Pdk::locate_in(tools_root).map_err(|e| R4lalV2Error::Pdk(e.to_string()))?;
    let design_bytes = read_verified(&pdk.design, DESIGN_NGSPICE_SHA256, "design.ngspice")?;
    let models_bytes = read_verified(&pdk.models, SM141064_NGSPICE_SHA256, "sm141064.ngspice")?;
    let bbox_bytes = read_verified(
        &pdk.bbox_models,
        SMBB000149_NGSPICE_SHA256,
        "smbb000149.ngspice",
    )?;

    let d_dst = dir.join("design.ngspice");
    let m_dst = dir.join("sm141064.ngspice");
    let b_dst = dir.join("smbb000149.ngspice");
    write_private_file(&d_dst, &design_bytes)?;
    write_private_file(&m_dst, &models_bytes)?;
    write_private_file(&b_dst, &bbox_bytes)?;

    let header = format!(
        ".include {}\n.param sw_stat_global=0 sw_stat_mismatch=0\n.lib {} {}\n",
        d_dst.display(),
        m_dst.display(),
        corner.gf180_lib()
    );
    Ok((header, None))
}

fn stage_asap7(
    dir: &Path,
    corner: Corner,
    tools_root: &Path,
) -> Result<(String, Option<PathBuf>), R4lalV2Error> {
    let osdi = tools_root.join("src/va/bsimcmg.osdi");
    let osdi_meta = fs::metadata(&osdi)
        .map_err(|_| R4lalV2Error::Pdk(format!("missing ASAP7 OSDI binary {}", osdi.display())))?;
    if !osdi_meta.is_file() || osdi_meta.len() == 0 {
        return Err(R4lalV2Error::Pdk(format!(
            "invalid ASAP7 OSDI binary {}",
            osdi.display()
        )));
    }
    let params_path = tools_root.join("src/va/bsimcmg_parameters.include");
    let params_src = read_bounded_utf8(&params_path, "bsimcmg_parameters.include")?;
    let valid = card::declared_params(&params_src);
    if valid.is_empty() {
        return Err(R4lalV2Error::Pdk(
            "empty BSIM-CMG declared parameter set".into(),
        ));
    }
    let pm_path = tools_root.join(format!(
        "src/asap7-models/7nm_{}_160803.pm",
        corner.asap7_code()
    ));
    let pm_src = read_bounded_utf8(&pm_path, "7nm_asap7_card")?;
    let converted = card::convert(&valid, &pm_src);
    let _summary = validate_asap7_converted_lib(&converted)?;

    let lib_path = dir.join(format!("asap7_{}.lib", corner.asap7_code()));
    write_private_file(&lib_path, converted.lib.as_bytes())?;
    let header = format!(".include {}\n", lib_path.display());
    Ok((header, Some(osdi)))
}

fn read_bounded_utf8(path: &Path, name: &'static str) -> Result<String, R4lalV2Error> {
    let file = File::open(path).map_err(|_| R4lalV2Error::Pdk(format!("missing file {name}")))?;
    let mut buf = Vec::new();
    file.take(MAX_MODEL_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| R4lalV2Error::Pdk(format!("failed to read {name}: {e}")))?;
    if buf.len() as u64 > MAX_MODEL_BYTES {
        return Err(R4lalV2Error::Pdk(format!(
            "model file {name} exceeds size bound"
        )));
    }
    String::from_utf8(buf).map_err(|_| R4lalV2Error::Pdk(format!("non-utf8 model file {name}")))
}

fn read_verified(
    path: &Path,
    expected_sha: &str,
    name: &'static str,
) -> Result<Vec<u8>, R4lalV2Error> {
    let meta =
        fs::metadata(path).map_err(|_| R4lalV2Error::Pdk(format!("missing pinned file {name}")))?;
    if !meta.is_file() || meta.len() > MAX_MODEL_BYTES {
        return Err(R4lalV2Error::Pdk(format!("invalid pinned file {name}")));
    }
    let file =
        File::open(path).map_err(|e| R4lalV2Error::Pdk(format!("failed to open {name}: {e}")))?;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_MODEL_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| R4lalV2Error::Pdk(format!("failed to read {name}: {e}")))?;
    if buf.len() as u64 > MAX_MODEL_BYTES {
        return Err(R4lalV2Error::Pdk(format!(
            "pinned file {name} exceeds size bound"
        )));
    }
    let actual = sha256_hex(&buf);
    if actual != expected_sha {
        return Err(R4lalV2Error::Pdk(format!(
            "SHA-256 mismatch on {name}: expected {expected_sha}, got {actual}"
        )));
    }
    Ok(buf)
}

fn make_private_dir(prefix: &str) -> Result<PathBuf, R4lalV2Error> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0..64u64 {
        let cand = base.join(format!("{prefix}-{pid}-{stamp}-{attempt}"));
        if create_private_dir_once(&cand).is_ok() {
            return Ok(cand);
        }
    }
    Err(R4lalV2Error::Simulation(
        "failed to create owner-only temporary workspace".into(),
    ))
}

#[cfg(unix)]
fn create_private_dir_once(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new().mode(0o700).create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn create_private_dir_once(path: &Path) -> std::io::Result<()> {
    fs::create_dir(path)
}

#[cfg(unix)]
fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), R4lalV2Error> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| R4lalV2Error::Simulation(format!("failed to stage file: {e}")))?;
    f.write_all(bytes)
        .map_err(|e| R4lalV2Error::Simulation(format!("failed to write staged file: {e}")))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| R4lalV2Error::Simulation(format!("failed to chmod staged file: {e}")))?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), R4lalV2Error> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| R4lalV2Error::Simulation(format!("failed to stage file: {e}")))?;
    f.write_all(bytes)
        .map_err(|e| R4lalV2Error::Simulation(format!("failed to write staged file: {e}")))
}
