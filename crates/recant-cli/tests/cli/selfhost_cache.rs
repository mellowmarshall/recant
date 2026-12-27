use crate::support::Temp;
use recant_workloads::sha256::digest;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const CC: &str = "cc";

pub(crate) const CFLAGS: [&str; 6] = [
    "-O1",
    "-std=c99",
    "-Wall",
    "-Wextra",
    "-Werror",
    "-pedantic",
];

fn file_digest(path: &Path) -> Vec<u8> {
    let mut f = std::fs::File::open(path).expect("open the recant binary");
    let mut chunk = vec![0u8; 1 << 20];
    let mut sums = Vec::new();
    loop {
        let mut n = 0;
        while n < chunk.len() {
            match f.read(&mut chunk[n..]).expect("read the recant binary") {
                0 => break,
                k => n += k,
            }
        }
        sums.extend(digest(&chunk[..n]));
        if n < chunk.len() {
            return sums;
        }
    }
}

fn toolchain() -> &'static [u8] {
    static ID: recant_meter::Once<Vec<u8>> = recant_meter::Once::new();
    ID.get_or_init(|| {
        let v = Command::new(CC)
            .arg("--version")
            .output()
            .expect("run cc --version");
        assert!(v.status.success(), "cc --version: {v:?}");
        let mut id = file_digest(Path::new(env!("CARGO_BIN_EXE_recant")));
        for part in [v.stdout.as_slice(), v.stderr.as_slice(), CC.as_bytes()]
            .into_iter()
            .chain(CFLAGS.map(str::as_bytes))
        {
            id.extend((part.len() as u64).to_le_bytes());
            id.extend(part);
        }
        id
    })
}

fn key(source: &str) -> String {
    let mut text = toolchain().to_vec();
    text.extend((source.len() as u64).to_le_bytes());
    text.extend(source.as_bytes());
    digest(&text).iter().map(|b| format!("{b:02x}")).collect()
}

fn sealed(from: &Temp, to: &Path) {
    std::fs::File::open(from.path())
        .and_then(|f| f.sync_all())
        .expect("sync a stage-1 cache file");
    std::fs::rename(from.path(), to).expect("publish a stage-1 cache file");
}

pub(crate) fn stage1_binary(source: &str, build: impl FnOnce(&Path)) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("selfhost-stage1");
    std::fs::create_dir_all(&dir).expect("the stage-1 cache directory");
    let key = key(source);
    let (bin, work) = (
        dir.join(format!("{key}.bin")),
        dir.join(format!("{key}.work")),
    );
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{key}.lock")))
        .expect("open the stage-1 cache lock");
    lock.lock().expect("lock the stage-1 cache entry");
    let stored = std::fs::read_to_string(&work)
        .ok()
        .and_then(|t| recant_meter::read_work(&t).ok())
        .filter(|_| bin.is_file());
    if let Some(w) = stored {
        recant_meter::charge_work(&w);
        return bin;
    }
    let (part_bin, part_work) = (Temp::new("stage1.bin"), Temp::new("stage1.work"));
    let ((), w) = recant_meter::measure(|| build(part_bin.path()));
    std::fs::write(part_work.path(), recant_meter::write_work(&w)).expect("write the stage-1 work");
    sealed(&part_work, &work);
    sealed(&part_bin, &bin);
    bin
}
