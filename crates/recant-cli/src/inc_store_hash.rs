#![doc = "Deterministic SHA-256 content addressing, toolchain fingerprinting, and transitive dependency hashing for `.recant/store`."]

use recant_smt::sha256::Hasher;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::{FILE as MANIFEST_FILE, Manifest};
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(crate) const STORE_VERSION: u32 = 1;

static TOOLCHAIN_ID: recant_meter::Once<Option<String>> = recant_meter::Once::new();

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DepList {
    pub(crate) imports: Vec<PathBuf>,
    pub(crate) manifests: Vec<PathBuf>,
    pub(crate) absent_manifests: Vec<PathBuf>,
    pub(crate) absent_files: Vec<PathBuf>,
    pub(crate) extra_files: Vec<PathBuf>,
    pub(crate) links: Vec<(PathBuf, PathBuf)>,
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn path_hex(path: &Path) -> String {
    hex_bytes(path.as_os_str().as_encoded_bytes())
}

pub(crate) fn opt_path_hex(path: Option<&Path>) -> String {
    path.map_or_else(String::new, path_hex)
}

#[cfg(unix)]
fn file_identity(meta: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
fn file_identity(_meta: &fs::Metadata) -> (u64, u64) {
    (0, 0)
}

pub(crate) fn file_fingerprint(path: &Path) -> Option<String> {
    let canon = canonical_regular(path)?;
    let meta = fs::metadata(&canon).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let (dev, ino) = file_identity(&meta);
    Some(format!(
        "p={}|len={}|mt={}.{}|id={dev}:{ino}",
        path_hex(&canon),
        meta.len(),
        mtime.as_secs(),
        mtime.subsec_nanos()
    ))
}

pub(crate) fn toolchain_id() -> Option<&'static str> {
    TOOLCHAIN_ID
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let fp = file_fingerprint(&exe)?;
            Some(format!("v={}|{fp}", env!("CARGO_PKG_VERSION")))
        })
        .as_deref()
}

pub(crate) fn is_regular_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file())
}

pub(crate) fn canonical_regular(path: &Path) -> Option<PathBuf> {
    if !is_regular_file(path) {
        return None;
    }
    fs::canonicalize(path).ok()
}

pub(crate) fn canonical_dir(path: &Path) -> Option<PathBuf> {
    if !fs::metadata(path).is_ok_and(|m| m.is_dir()) {
        return None;
    }
    fs::canonicalize(path).ok()
}

pub(crate) fn canonical_opt_file(path: Option<&str>) -> Option<Option<PathBuf>> {
    match path {
        None => Some(None),
        Some(p) => Some(Some(canonical_regular(Path::new(p))?)),
    }
}

pub(crate) fn store_root(start_dir: &Path) -> Option<PathBuf> {
    for dir in start_dir.ancestors() {
        let manifest = dir.join(MANIFEST_FILE);
        if fs::symlink_metadata(&manifest).is_ok() {
            if !fs::metadata(&manifest).is_ok_and(|m| m.is_file()) {
                return None;
            }
            return Some(dir.join(".recant").join("store"));
        }
        match fs::symlink_metadata(dir.join(".git")) {
            Ok(_) => return Some(dir.join(".recant").join("store")),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(start_dir.join(".recant").join("store"))
}

pub(crate) fn stdlib_key(entry: &Path) -> String {
    let roots = recant_syntax::stdlib_roots(entry);
    let mut h = Hasher::new();
    feed_str(&mut h, b"kind", "stdlib");
    for root in roots {
        feed_path(&mut h, b"root", &root);
        if let Ok(canon) = fs::metadata(&root).and_then(|_| fs::canonicalize(&root)) {
            feed_path(&mut h, b"canon", &canon);
        }
    }
    h.finish_hex()
}

pub(crate) fn z3_key() -> String {
    let bin = recant_smt::solver::binary_path();
    let Some(fp) = file_fingerprint(&bin) else {
        return format!("missing:{}", path_hex(&bin));
    };
    format!("present:{}:{fp}", recant_smt::solver::pin())
}

fn feed_bytes(h: &mut Hasher, tag: &[u8], bytes: &[u8]) {
    h.update(tag);
    h.update(b"\0");
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

fn feed_str(h: &mut Hasher, tag: &[u8], text: &str) {
    feed_bytes(h, tag, text.as_bytes());
}

fn feed_path(h: &mut Hasher, tag: &[u8], path: &Path) {
    feed_bytes(h, tag, path.as_os_str().as_encoded_bytes());
}

pub(crate) fn entry_index_key(
    entry_canon: &Path,
    entry_bytes: &[u8],
    stdlib: &str,
    scope: &str,
) -> Option<String> {
    let tc = toolchain_id()?;
    let mut h = Hasher::new();
    feed_str(&mut h, b"kind", "deps");
    feed_bytes(&mut h, b"ver", &STORE_VERSION.to_le_bytes());
    feed_str(&mut h, b"tc", tc);
    feed_str(&mut h, b"scope", scope);
    feed_path(&mut h, b"entry", entry_canon);
    feed_str(&mut h, b"stdlib", stdlib);
    feed_bytes(&mut h, b"src", entry_bytes);
    Some(h.finish_hex())
}

pub(crate) fn content_digest(
    command: &str,
    mode_key: &str,
    stdlib: &str,
    entry_canon: &Path,
    entry_bytes: &[u8],
    deps: &DepList,
) -> Option<String> {
    let tc = toolchain_id()?;
    for absent in deps.absent_manifests.iter().chain(&deps.absent_files) {
        match fs::symlink_metadata(absent) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    for (logical, canonical) in &deps.links {
        if fs::canonicalize(logical).ok().as_deref() != Some(canonical.as_path()) {
            return None;
        }
    }
    let mut h = Hasher::new();
    feed_str(&mut h, b"kind", "content");
    feed_bytes(&mut h, b"ver", &STORE_VERSION.to_le_bytes());
    feed_str(&mut h, b"tc", tc);
    feed_str(&mut h, b"cmd", command);
    feed_str(&mut h, b"mode", mode_key);
    feed_str(&mut h, b"stdlib", stdlib);
    feed_path(&mut h, b"entry", entry_canon);
    feed_bytes(&mut h, b"src", entry_bytes);
    for (tag, list) in [
        (&b"imp"[..], &deps.imports),
        (&b"man"[..], &deps.manifests),
        (&b"ext"[..], &deps.extra_files),
    ] {
        for path in list {
            if !is_regular_file(path) {
                return None;
            }
            let bytes = fs::read(path).ok()?;
            feed_path(&mut h, tag, path);
            feed_bytes(&mut h, b"data", &bytes);
        }
    }
    for path in &deps.absent_manifests {
        feed_path(&mut h, b"no_man", path);
    }
    for path in &deps.absent_files {
        feed_path(&mut h, b"no_file", path);
    }
    for (logical, canonical) in &deps.links {
        feed_path(&mut h, b"lnk_l", logical);
        feed_path(&mut h, b"lnk_c", canonical);
    }
    Some(h.finish_hex())
}

pub(crate) fn render_digest(
    content: &str,
    format: &str,
    display: &str,
    batch: bool,
    sarif_cwd: Option<&str>,
) -> String {
    let mut h = Hasher::new();
    feed_str(&mut h, b"kind", "render");
    feed_bytes(&mut h, b"ver", &STORE_VERSION.to_le_bytes());
    feed_str(&mut h, b"content", content);
    feed_str(&mut h, b"fmt", format);
    feed_str(&mut h, b"display", display);
    feed_bytes(&mut h, b"batch", &[u8::from(batch)]);
    if let Some(cwd) = sarif_cwd {
        feed_str(&mut h, b"cwd", cwd);
    }
    h.finish_hex()
}

fn ensure_utf8(path: &Path) -> Option<()> {
    path.to_str().map(|_| ())
}

fn abs_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn record_link(
    logical: &Path,
    canonical: &Path,
    always: bool,
    links: &mut BTreeSet<(PathBuf, PathBuf)>,
) -> Option<()> {
    let abs = abs_path(logical);
    ensure_utf8(&abs)?;
    ensure_utf8(canonical)?;
    if always || abs != canonical {
        if fs::canonicalize(&abs).ok().as_deref() != Some(canonical) {
            return None;
        }
        links.insert((abs, canonical.to_path_buf()));
    }
    Some(())
}

fn collect_absent_manifests(
    start_dir: &Path,
    known_manifests: &BTreeSet<PathBuf>,
    out: &mut BTreeSet<PathBuf>,
) -> Option<()> {
    let cur = canonical_dir(start_dir)?;
    for dir in cur.ancestors() {
        let cand = dir.join(MANIFEST_FILE);
        match fs::symlink_metadata(&cand) {
            Ok(_) => {
                let canon = canonical_regular(&cand)?;
                if !known_manifests.contains(&canon) {
                    return None;
                }
                break;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                ensure_utf8(&cand)?;
                out.insert(cand);
            }
            Err(_) => return None,
        }
        match fs::symlink_metadata(dir.join(".git")) {
            Ok(_) => break,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(())
}

fn collect_legacy_budget_probes(
    entry_canon: &Path,
    absent_files: &mut BTreeSet<PathBuf>,
    links: &mut BTreeSet<(PathBuf, PathBuf)>,
) -> Option<()> {
    for dir in entry_canon.ancestors().skip(1) {
        let cand = dir.join(crate::energy_budget::PATH);
        match fs::symlink_metadata(&cand) {
            Ok(_) => {
                let canon = canonical_regular(&cand)?;
                record_link(&cand, &canon, true, links)?;
                break;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                ensure_utf8(&cand)?;
                absent_files.insert(cand);
            }
            Err(_) => return None,
        }
    }
    Some(())
}

pub(crate) fn collect_verified_deps(
    context_dir: &Path,
    entry_canon: &Path,
    entry_bytes: &[u8],
    manifest: Option<&Manifest>,
    snapshot: &ImportSnapshot,
    extra_paths: &[&Path],
    track_legacy_budgets: bool,
) -> Option<DepList> {
    if !is_regular_file(entry_canon) || fs::read(entry_canon).ok()?.as_slice() != entry_bytes {
        return None;
    }
    if !snapshot.existing_read_errors().is_empty() || snapshot.has_untracked_import_error() {
        return None;
    }
    let mut manifests = BTreeSet::new();
    let mut links = BTreeSet::new();
    for m in manifest.into_iter().chain(snapshot.manifests().iter()) {
        let canon = canonical_regular(m.path())?;
        let text = fs::read_to_string(&canon).ok()?;
        if Manifest::parse(m.path(), &text).ok().as_ref() != Some(m) {
            return None;
        }
        ensure_utf8(&canon)?;
        record_link(m.path(), &canon, false, &mut links)?;
        if !m.remote_dependencies.is_empty() {
            return None;
        }
        for dep_rel in m.dependencies.values() {
            let dep_logical = m.root().join(dep_rel);
            if let Ok(dep_canon) =
                fs::metadata(&dep_logical).and_then(|_| fs::canonicalize(&dep_logical))
            {
                record_link(&dep_logical, &dep_canon, false, &mut links)?;
            }
        }
        manifests.insert(canon);
    }
    for bad_path in snapshot.bad_manifests().keys() {
        let canon = canonical_regular(bad_path)?;
        let text = fs::read_to_string(&canon).ok()?;
        if Manifest::parse(bad_path, &text).is_ok() {
            return None;
        }
        ensure_utf8(&canon)?;
        record_link(bad_path, &canon, false, &mut links)?;
        manifests.insert(canon);
    }
    let mut imports = BTreeSet::new();
    let mut absent_manifests = BTreeSet::new();
    collect_absent_manifests(context_dir, &manifests, &mut absent_manifests)?;
    if let Some(parent) = entry_canon.parent() {
        collect_absent_manifests(parent, &manifests, &mut absent_manifests)?;
    }
    for (key, src) in snapshot.by_key() {
        let canon = canonical_regular(key)?;
        if fs::read(&canon).ok()?.as_slice() != src.as_bytes() {
            return None;
        }
        ensure_utf8(&canon)?;
        if let Some(parent) = canon.parent() {
            collect_absent_manifests(parent, &manifests, &mut absent_manifests)?;
        }
        imports.insert(canon);
    }
    for logical in snapshot.by_path().keys() {
        let canon = canonical_regular(logical)?;
        record_link(logical, &canon, false, &mut links)?;
    }
    for (logical, canon) in snapshot.probed_links() {
        record_link(logical, canon, false, &mut links)?;
    }
    let mut absent_files = BTreeSet::new();
    for missing in snapshot
        .missing_read_errors()
        .keys()
        .chain(snapshot.probed_absent().iter())
    {
        match fs::symlink_metadata(missing) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                ensure_utf8(missing)?;
                absent_files.insert(missing.clone());
            }
            _ => return None,
        }
    }
    if track_legacy_budgets && manifest.is_none() {
        collect_legacy_budget_probes(entry_canon, &mut absent_files, &mut links)?;
    }
    let mut extra_files = BTreeSet::new();
    for path in extra_paths {
        let canon = canonical_regular(path)?;
        ensure_utf8(&canon)?;
        record_link(path, &canon, false, &mut links)?;
        extra_files.insert(canon);
    }
    Some(DepList {
        imports: imports.into_iter().collect(),
        manifests: manifests.into_iter().collect(),
        absent_manifests: absent_manifests.into_iter().collect(),
        absent_files: absent_files.into_iter().collect(),
        extra_files: extra_files.into_iter().collect(),
        links: links.into_iter().collect(),
    })
}
