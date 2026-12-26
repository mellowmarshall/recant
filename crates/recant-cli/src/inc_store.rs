#![doc = "Atomic content-addressed `.recant/store` persistence, safe corrupt-entry fallback, and phase telemetry."]

use crate::inc_store_hash::{DepList, STORE_VERSION};
use crate::inc_store_json::{
    CheckBatchRecord, CheckSingleRecord, LintFileRecord, PassRecord, PhaseTrace, TestFileRecord,
    decode_check_batch, decode_check_single, decode_deps, decode_lint, decode_pass, decode_test,
    encode_check_batch, encode_check_single, encode_deps, encode_lint, encode_pass, encode_test,
    encode_trace,
};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub(crate) struct Store {
    base: PathBuf,
}

impl Store {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            base: root.join(format!("v{STORE_VERSION}")),
        }
    }

    fn deps_path(&self, key: &str) -> PathBuf {
        self.base.join("deps").join(format!("{key}.json"))
    }

    fn verdict_path(&self, key: &str) -> PathBuf {
        self.base.join("verdicts").join(format!("{key}.json"))
    }

    fn pass_path(&self, key: &str) -> PathBuf {
        self.base.join("pass").join(format!("{key}.json"))
    }

    pub(crate) fn read_deps(&self, key: &str) -> Option<DepList> {
        let text = read_bounded(&self.deps_path(key))?;
        decode_deps(&text)
    }

    pub(crate) fn write_deps(&self, key: &str, deps: &DepList) {
        if let Some(encoded) = encode_deps(deps) {
            atomic_write(&self.deps_path(key), encoded.as_bytes());
        }
    }

    pub(crate) fn read_check_single(&self, key: &str) -> Option<CheckSingleRecord> {
        let text = read_bounded(&self.verdict_path(key))?;
        decode_check_single(&text, key)
    }

    pub(crate) fn write_check_single(&self, record: &CheckSingleRecord) {
        atomic_write(
            &self.verdict_path(&record.digest),
            encode_check_single(record).as_bytes(),
        );
    }

    pub(crate) fn read_check_batch(&self, key: &str) -> Option<CheckBatchRecord> {
        let text = read_bounded(&self.verdict_path(key))?;
        decode_check_batch(&text, key)
    }

    pub(crate) fn write_check_batch(&self, record: &CheckBatchRecord) {
        atomic_write(
            &self.verdict_path(&record.digest),
            encode_check_batch(record).as_bytes(),
        );
    }

    pub(crate) fn read_lint(&self, key: &str) -> Option<LintFileRecord> {
        let text = read_bounded(&self.verdict_path(key))?;
        decode_lint(&text, key)
    }

    pub(crate) fn write_lint(&self, record: &LintFileRecord) {
        atomic_write(
            &self.verdict_path(&record.digest),
            encode_lint(record).as_bytes(),
        );
    }

    pub(crate) fn read_test(&self, key: &str) -> Option<TestFileRecord> {
        let text = read_bounded(&self.verdict_path(key))?;
        decode_test(&text, key)
    }

    pub(crate) fn write_test(&self, record: &TestFileRecord) {
        atomic_write(
            &self.verdict_path(&record.digest),
            encode_test(record).as_bytes(),
        );
    }

    pub(crate) fn read_pass(&self, content_digest: &str) -> Option<PassRecord> {
        let text = read_bounded(&self.pass_path(content_digest))?;
        decode_pass(&text, content_digest)
    }

    pub(crate) fn write_pass(&self, record: &PassRecord) {
        atomic_write(
            &self.pass_path(&record.digest),
            encode_pass(record).as_bytes(),
        );
    }
}

fn read_bounded(path: &Path) -> Option<String> {
    let pre = fs::metadata(path).ok()?;
    if !pre.is_file() || pre.len() > MAX_ENTRY_BYTES {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_ENTRY_BYTES {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_ENTRY_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_ENTRY_BYTES).then_some(text)
}

fn atomic_write(path: &Path, bytes: &[u8]) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let pid = std::process::id();
    let mut created = None;
    for _ in 0..32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".tmp.{pid}.{seq}"));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => {
                created = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return,
        }
    }
    let Some((tmp, mut file)) = created else {
        return;
    };
    if file.write_all(bytes).is_err() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return;
    }
    drop(file);
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

pub(crate) fn emit_trace(trace: &PhaseTrace) {
    warn!("{}", encode_trace(trace));
}

pub(crate) fn charge_meter(work_text: &str) {
    if !work_text.is_empty()
        && recant_meter::active()
        && let Ok(work) = recant_meter::read_work(work_text)
    {
        recant_meter::charge_work(&work);
    }
}

pub(crate) fn write_stderr_raw(text: &str) {
    if !text.is_empty() {
        let _ = std::io::stderr().write_all(text.as_bytes());
    }
}
