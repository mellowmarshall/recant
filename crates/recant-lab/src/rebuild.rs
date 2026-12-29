use crate::normalize::canonical;
use crate::schema::{SCHEMA, TABLES, Table, card_id, now, record};
use crate::store::{connect, lock, replay, stage_card};
use anyhow::{Result, ensure};
use rusqlite::{Connection, ErrorCode};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

fn live_counts(path: &Path) -> Result<Option<[i64; 3]>> {
    if !path.try_exists()? {
        return Ok(Some([0; 3]));
    }
    let read = || -> Result<_> {
        let conn = connect(path)?;
        let mut counts = [0; 3];
        for (i, t) in TABLES.into_iter().enumerate() {
            if conn.table_exists(None, t.name())? {
                counts[i] = t.count(&conn)?;
            }
        }
        Ok(counts)
    };
    match read() {
        Ok(counts) => Ok(Some(counts)),
        Err(e)
            if matches!(
                e.downcast_ref::<rusqlite::Error>()
                    .and_then(|x| x.sqlite_error_code()),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn card_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = vec![];
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.extension().is_some_and(|e| e == "json") {
            ensure!(!p.is_dir(), "invalid card file");
            files.push(p);
        }
    }
    files.sort();
    Ok(files)
}

fn recover_cards(db: &Connection, dir: &Path, mirror: &mut NamedTempFile) -> Result<usize> {
    let mut count = 0;
    for path in card_files(dir)? {
        let raw: Value = serde_json::from_reader(File::open(path)?)?;
        let row = Table::Cards.normalize(&raw, &now(db)?, true)?;
        if Table::Cards.existing(db, &row)?.is_none() {
            writeln!(mirror, "{}", canonical(&row)?)?;
            Table::Cards.put(db, &row)?;
            count += 1;
        }
    }
    Ok(count)
}

#[doc = "Validate and stage a complete replacement before switching the live database."]
pub fn rebuild(root: &Path, allow_missing: bool, allow_shrink: bool) -> Result<Value> {
    let _lock = lock(root, true)?;
    let db = root.join("lab.db");
    let dir = root.join("cards");
    let live = live_counts(&db)?;
    let tmp = NamedTempFile::new_in(root)?;
    let mut conn = connect(tmp.path())?;
    conn.execute_batch(SCHEMA)?;
    let tx = conn.transaction()?;
    let mut mirrors = vec![];
    let mut result = json!({});
    let mut total = 0;
    for (i, table) in TABLES.into_iter().enumerate() {
        let path = table.mirror(root);
        let replayed = if path.try_exists()? {
            replay(&tx, root, table, 0, None)?
        } else {
            ensure!(
                allow_missing,
                "missing {}, pass --allow-missing",
                path.display()
            );
            ensure!(allow_shrink, "missing mirror, also pass --allow-shrink");
            let mut mirror = NamedTempFile::new_in(root)?;
            let count = if table == Table::Cards && dir.try_exists()? {
                recover_cards(&tx, &dir, &mut mirror)?
            } else {
                0
            };
            mirror.as_file().sync_all()?;
            table.set_offset(&tx, mirror.as_file().metadata()?.len())?;
            mirrors.push((mirror, path));
            count
        };
        let count = table.count(&tx)?;
        let name = table.name();
        if live.is_some_and(|counts| counts[i] > count) {
            ensure!(
                allow_shrink,
                "refusing to shrink {name}, pass --allow-shrink"
            );
            ensure!(
                allow_missing,
                "refusing to shrink {name}, also pass --allow-missing"
            );
        }
        result[format!("replayed_{name}")] = replayed.into();
        result[name] = count.into();
        total += count;
    }
    ensure!(
        allow_shrink || live.is_some() || total > 0,
        "refusing to replace corrupt database with empty mirrors, pass --allow-shrink"
    );
    tx.commit()?;
    let check: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(
        check == "ok",
        "rebuilt database failed integrity check: {check}"
    );
    fs::create_dir_all(&dir)?;
    NamedTempFile::new_in(&dir)?;
    let mut staged = vec![];
    let mut keep = BTreeSet::new();
    let mut cards = conn.prepare("SELECT * FROM cards ORDER BY card_id")?;
    for row in cards.query_map([], record)? {
        let row = row?;
        keep.insert(format!("{}.json", card_id(&row)?));
        staged.push(stage_card(&dir, &row)?);
    }
    drop(cards);
    let previous = card_files(&dir)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.close().map_err(|(_, e)| e)?;
    tmp.as_file().sync_all()?;
    for name in ["lab.db-wal", "lab.db-shm", "lab.db-journal"] {
        let path = root.join(name);
        ensure!(!path.try_exists()?, "SQLite sidecar {name} still active");
    }
    for (mirror, path) in mirrors {
        mirror.persist_noclobber(path)?;
    }
    tmp.persist(db)?;
    File::open(root)?.sync_all()?;
    for (card, path) in staged {
        card.persist(path)?;
    }
    for p in previous {
        if !p
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| keep.contains(name))
        {
            fs::remove_file(p)?;
        }
    }
    File::open(dir)?.sync_all()?;
    Ok(result)
}
