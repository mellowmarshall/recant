#![doc = "Private owner-only temporary workspace staging for checksum-verified GF180MCU snapshots and ASAP7 BSIM-CMG OSDI model conversion."]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::asap7;
use crate::gf180_r4lal::{
    DESIGN_NGSPICE_SHA256, Gf180Pdk, SM141064_NGSPICE_SHA256, SMBB000149_NGSPICE_SHA256, sha256_hex,
};

use super::R4lalV2Error;
use super::spec::{Corner, ProcessNode};

const MAX_MODEL_BYTES: u64 = 8 * 1024 * 1024;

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
    if !osdi.is_file() {
        return Err(R4lalV2Error::Pdk(format!(
            "missing ASAP7 OSDI binary {}",
            osdi.display()
        )));
    }
    let converted = asap7::cards(tools_root, corner.asap7_code()).map_err(R4lalV2Error::Pdk)?;
    if converted.trim().is_empty() || !converted.contains("bsimcmg_va") {
        return Err(R4lalV2Error::Pdk(
            "converted ASAP7 card library is empty or missing bsimcmg_va models".into(),
        ));
    }
    let lib_path = dir.join(format!("asap7_{}.lib", corner.asap7_code()));
    write_private_file(&lib_path, converted.as_bytes())?;
    let header = format!(".include {}\n", lib_path.display());
    Ok((header, Some(osdi)))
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
    let mut file =
        File::open(path).map_err(|e| R4lalV2Error::Pdk(format!("failed to open {name}: {e}")))?;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut buf)
        .map_err(|e| R4lalV2Error::Pdk(format!("failed to read {name}: {e}")))?;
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
