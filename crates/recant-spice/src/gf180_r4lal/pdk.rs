#![doc = "Pinned GlobalFoundries GF180MCU BSIM4 PDK model locator and SHA-256 verification."]

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::asap7;

use super::Gf180Error;

const MAX_PDK_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[doc = "Upstream repository for the open GlobalFoundries GF180MCU primitive models."]
pub const GF180_SOURCE_REPO: &str = "google/globalfoundries-pdk-libs-gf180mcu_fd_pr";
#[doc = "Pinned upstream commit SHA for the GF180MCU BSIM4 ngspice model library."]
pub const GF180_PINNED_COMMIT: &str = "9f992d5a9186d1f7820c58f039c484ad35b2edea";
#[doc = "Expected SHA-256 digest of design.ngspice."]
pub const DESIGN_NGSPICE_SHA256: &str =
    "8d9721a5bf8f079d3fddbd03339af9a0c84d4feb06db8e06465fbd02c7500508";
#[doc = "Expected SHA-256 digest of sm141064.ngspice."]
pub const SM141064_NGSPICE_SHA256: &str =
    "73fc67d38747d95ce03f3c2ba5f0a25c98f56a293363a9df4c971a3a28a3dcda";
#[doc = "Expected SHA-256 digest of smbb000149.ngspice."]
pub const SMBB000149_NGSPICE_SHA256: &str =
    "3b0995ba269b6cbc468f34fe977c4d21b0faa2935e02f4b2a5d24f58ea66affe";

#[doc = "Relative directory inside the tools root holding the pinned GF180MCU ngspice files."]
pub const PDK_REL_DIR: &str = "pdk/gf180mcuD/models/ngspice";

#[doc = "Resolved and checksum-verified GF180MCU ngspice model paths."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf180Pdk {
    #[doc = "Absolute path to design.ngspice."]
    pub design: PathBuf,
    #[doc = "Absolute path to sm141064.ngspice."]
    pub models: PathBuf,
    #[doc = "Absolute path to smbb000149.ngspice."]
    pub bbox_models: PathBuf,
}

impl Gf180Pdk {
    #[doc = "Construct symbolic model paths for deterministic offline deck generation without touching the filesystem."]
    pub fn symbolic(root: &Path) -> Self {
        Self {
            design: root.join("design.ngspice"),
            models: root.join("sm141064.ngspice"),
            bbox_models: root.join("smbb000149.ngspice"),
        }
    }

    #[doc = "Locate and SHA-256-verify the pinned GF180MCU files under a tools root."]
    pub fn locate_in(tools_dir: &Path) -> Result<Self, Gf180Error> {
        let dir = tools_dir.join(PDK_REL_DIR);
        let pdk = Self::symbolic(&dir);
        pdk.verify()?;
        Ok(pdk)
    }

    #[doc = "Verify all three pinned GF180MCU model files against their SHA-256 digests."]
    pub fn verify(&self) -> Result<(), Gf180Error> {
        let _ = read_and_verify_file(&self.design, DESIGN_NGSPICE_SHA256, "design.ngspice")?;
        let _ = read_and_verify_file(&self.models, SM141064_NGSPICE_SHA256, "sm141064.ngspice")?;
        let _ = read_and_verify_file(
            &self.bbox_models,
            SMBB000149_NGSPICE_SHA256,
            "smbb000149.ngspice",
        )?;
        Ok(())
    }

    pub(super) fn verify_and_snapshot(&self) -> Result<VerifiedPdkSnapshot, Gf180Error> {
        let design_bytes =
            read_and_verify_file(&self.design, DESIGN_NGSPICE_SHA256, "design.ngspice")?;
        let model_bytes =
            read_and_verify_file(&self.models, SM141064_NGSPICE_SHA256, "sm141064.ngspice")?;
        let bbox_bytes = read_and_verify_file(
            &self.bbox_models,
            SMBB000149_NGSPICE_SHA256,
            "smbb000149.ngspice",
        )?;
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut dir = None;
        for attempt in 0..64u64 {
            let cand = base.join(format!("recant-gf180-pdk-{pid}-{stamp}-{attempt}"));
            if create_private_dir(&cand).is_ok() {
                dir = Some(cand);
                break;
            }
        }
        let dir = dir.ok_or_else(|| {
            Gf180Error::Simulation("failed to create private PDK snapshot".into())
        })?;
        let pdk = Self::symbolic(&dir);
        let write_all = || -> std::io::Result<()> {
            write_private_file(&pdk.design, &design_bytes)?;
            write_private_file(&pdk.models, &model_bytes)?;
            write_private_file(&pdk.bbox_models, &bbox_bytes)?;
            Ok(())
        };
        if let Err(err) = write_all() {
            let _ = fs::remove_dir_all(&dir);
            return Err(Gf180Error::Simulation(format!(
                "failed to populate private PDK snapshot: {err}"
            )));
        }
        Ok(VerifiedPdkSnapshot { dir, pdk })
    }

    #[doc = "Locate and SHA-256-verify the pinned GF180MCU PDK via the workspace tools locator."]
    pub fn locate() -> Result<Self, Gf180Error> {
        Self::locate_in(&asap7::tools_dir())
    }
}

pub(super) struct VerifiedPdkSnapshot {
    dir: PathBuf,
    pdk: Gf180Pdk,
}

impl VerifiedPdkSnapshot {
    pub(super) fn pdk(&self) -> &Gf180Pdk {
        &self.pdk
    }
}

impl Drop for VerifiedPdkSnapshot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    fs::create_dir(path)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(bytes)
}

#[cfg(all(test, unix))]
mod permission_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn private_snapshot_helpers_enforce_owner_only_modes() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "recant-gf180-perm-test-{}-{stamp}",
            std::process::id()
        ));
        create_private_dir(&dir).unwrap();
        let file = dir.join("design.ngspice");
        write_private_file(&file, b"* test\n").unwrap();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[doc = "MOSFET netlist syntax required by the pinned GF180MCU sm141064.ngspice wrapper."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceSyntax {
    #[doc = "Instantiate the mismatch wrapper subcircuit (X...) at unit multiplicity for per-device agauss mismatch."]
    SubcktMismatch,
    #[doc = "Instantiate the binned BSIM4 model directly (M... m=mult) because the upstream subcircuit header declares m=1 without forwarding m=m to the inner device."]
    DirectModelScaled,
}

impl DeviceSyntax {
    #[doc = "Select the sound MOSFET syntax for the requested multiplicity and mismatch flag."]
    pub fn select(mult: usize, mismatch: bool) -> Result<Self, Gf180Error> {
        if mult == 0 {
            return Err(Gf180Error::InvalidParameter("ring multiplicity"));
        }
        if mismatch {
            if mult != 1 {
                return Err(Gf180Error::InvalidParameter(
                    "mismatch requires unit multiplicity",
                ));
            }
            Ok(Self::SubcktMismatch)
        } else if mult == 1 {
            Ok(Self::SubcktMismatch)
        } else {
            Ok(Self::DirectModelScaled)
        }
    }

    #[doc = "Leading SPICE element prefix for this syntax."]
    pub fn prefix(self) -> char {
        match self {
            Self::SubcktMismatch => 'X',
            Self::DirectModelScaled => 'M',
        }
    }
}

fn read_and_verify_file(
    path: &Path,
    expected_hex: &'static str,
    name: &'static str,
) -> Result<Vec<u8>, Gf180Error> {
    let file = File::open(path).map_err(|_| Gf180Error::PdkMissing(name))?;
    let mut bytes = Vec::new();
    file.take(MAX_PDK_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Gf180Error::PdkMissing(name))?;
    if (bytes.len() as u64) > MAX_PDK_FILE_BYTES {
        return Err(Gf180Error::PdkChecksumMismatch {
            file: name,
            expected: expected_hex,
            actual: "oversized".into(),
        });
    }
    let actual = sha256_hex(&bytes);
    if actual != expected_hex {
        return Err(Gf180Error::PdkChecksumMismatch {
            file: name,
            expected: expected_hex,
            actual,
        });
    }
    Ok(bytes)
}

#[doc = "Compute a lowercase hexadecimal FIPS 180-4 SHA-256 digest without external crate dependencies."]
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(out, "{word:08x}");
    }
    out
}
