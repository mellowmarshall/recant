use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub(super) type Seed = (String, Vec<u32>);

pub(super) fn check_dir(dir: &str) -> Result<bool, String> {
    let root = Path::new(dir);
    match fs::symlink_metadata(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("--corpus {dir}: {e}")),
        Ok(m) if !m.is_dir() => Err(format!("--corpus {dir} is not a directory")),
        Ok(_) => Ok(true),
    }
}

pub(super) fn load(dir: &str, width: usize) -> Result<Vec<Seed>, String> {
    if !check_dir(dir)? {
        return Ok(Vec::new());
    }
    let root = Path::new(dir);
    let mut files = Vec::new();
    for entry in fs::read_dir(root).map_err(|e| format!("--corpus {dir}: {e}"))? {
        let entry = entry.map_err(|e| format!("--corpus {dir}: {e}"))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_file() && path.extension().is_some_and(|x| x == "seed") {
            files.push((entry.file_name(), path));
        }
    }
    files.sort();
    files
        .into_iter()
        .map(|(_, path)| {
            let shown = path.display().to_string();
            let text = fs::read_to_string(&path).map_err(|e| format!("{shown}: {e}"))?;
            let words = parse(&text, width).map_err(|e| format!("corpus seed {shown}: {e}"))?;
            Ok((shown, words))
        })
        .collect()
}

fn parse(text: &str, width: usize) -> Result<Vec<u32>, String> {
    let mut data = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let line = data.next().ok_or("no data line")?;
    if data.next().is_some() {
        return Err("more than one data line".into());
    }
    let words = match line {
        "[]" => Vec::new(),
        _ => line
            .split(',')
            .map(recant_ast::runs::word)
            .collect::<Result<Vec<_>, _>>()?,
    };
    if words.len() != width {
        return Err(format!("has {} words; expected {width}", words.len()));
    }
    Ok(words)
}

fn fnv1a(input: &[u32]) -> u64 {
    input
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

pub(super) fn save(dir: &str, property: &str, seed: u64, input: &[u32]) -> io::Result<String> {
    let root = Path::new(dir);
    fs::create_dir_all(root)?;
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::Error::other("not a directory"));
    }
    let target = root.join(format!("fail-{:016x}.seed", fnv1a(input)));
    let words = match input {
        [] => "[]".to_string(),
        _ => input
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(","),
    };
    let body = format!("# property: {property}\n# seed: {seed}\n{words}\n");
    let (temp, mut file) = (0..100)
        .find_map(|i| {
            let temp = root.join(format!(".recant-seed-{}-{i}", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                result => Some(result.map(|file| (temp, file))),
            }
        })
        .ok_or_else(|| io::Error::other("could not reserve a temporary file"))??;
    let result = (|| {
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map(|()| target.display().to_string())
}
