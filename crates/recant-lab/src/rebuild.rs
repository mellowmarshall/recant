use crate::normalize::canonical;
use crate::schema::{SCHEMA, TABLES, Table, card_id, now, record};
use crate::store::{
    check_cards_dir, check_sidecars, connect, lock, remove_sidecars, replay, require_regular_file,
    stage_card,
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, ErrorCode};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

enum Live {
    Missing,
    Corrupt,
    Counts {
        counts: [i64; 3],
        cards: BTreeSet<String>,
        dead: BTreeSet<DeadKey>,
        failures: BTreeSet<(String, String)>,
    },
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum DeadKey {
    Card(String, String),
    Tag(String, String, String),
    Rule(String, String, Vec<String>),
}

fn dead_keys(conn: &Connection) -> Result<BTreeSet<DeadKey>> {
    let mut stmt =
        conn.prepare("SELECT card_id,domain,tags_json,measured_json FROM cards WHERE kind='DEAD'")?;
    let mut keys = BTreeSet::new();
    for row in stmt.query_map([], record)? {
        let row = row?;
        let id = card_id(&row)?.to_owned();
        let domain = crate::normalize::text(&row, "domain").to_lowercase();
        keys.insert(DeadKey::Card(id.clone(), domain.clone()));
        for tag in crate::normalize::strings(&row, "tags")? {
            keys.insert(DeadKey::Tag(id.clone(), domain.clone(), tag.to_lowercase()));
        }
        let measured = crate::normalize::field(&row, "measured", json!({}))?;
        crate::rules::parse(&measured)?;
        for rule in measured["match_rules"].as_array().into_iter().flatten() {
            let mut conditions = rule["all"]
                .as_array()
                .unwrap()
                .iter()
                .map(canonical)
                .collect::<Result<Vec<_>>>()?;
            conditions.sort();
            keys.insert(DeadKey::Rule(id.clone(), domain.clone(), conditions));
        }
    }
    Ok(keys)
}

fn failure_keys(conn: &Connection) -> Result<BTreeSet<(String, String)>> {
    let mut stmt = conn.prepare(crate::retry::FAILURE_KEYS)?;
    Ok(stmt
        .query_map([], |row| Ok((row.get(1)?, row.get(0)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn live_counts(path: &Path, allow_shrink: bool) -> Result<Live> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Live::Missing),
        Err(e) => return Err(e.into()),
        Ok(m) => m,
    };
    ensure!(meta.is_file(), "{} is not a regular file", path.display());
    if meta.len() == 0 {
        return Ok(Live::Corrupt);
    }
    let read = || -> Result<_> {
        let conn = connect(path)?;
        let mut counts = [0; 3];
        let mut ids = BTreeSet::new();
        let mut dead = BTreeSet::new();
        let mut failures = BTreeSet::new();
        for (i, t) in TABLES.into_iter().enumerate() {
            if !conn.table_exists(None, t.name())? {
                continue;
            }
            counts[i] = t.count(&conn)?;
            if t == Table::Runs {
                failures = failure_keys(&conn)?;
            } else if t == Table::Cards {
                if !allow_shrink {
                    dead = dead_keys(&conn)?;
                }
                let mut cards = conn.prepare("SELECT card_id FROM cards")?;
                for id in cards.query_map([], |row| row.get::<_, String>(0))? {
                    ids.insert(id?);
                }
            }
        }
        Ok(Live::Counts {
            counts,
            cards: ids,
            dead,
            failures,
        })
    };
    match read() {
        Ok(live) => Ok(live),
        Err(e)
            if matches!(
                e.downcast_ref::<rusqlite::Error>()
                    .and_then(|x| x.sqlite_error_code()),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            Ok(Live::Corrupt)
        }
        Err(e) => Err(e),
    }
}

fn known_card(live: &Live, path: &Path) -> bool {
    let Live::Counts { cards: ids, .. } = live else {
        return false;
    };
    let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    ids.contains(id)
        && fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        && fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .is_some_and(|card| card["card_id"] == id)
}

fn card_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = vec![];
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.extension().is_some_and(|e| e == "json") {
            ensure!(
                fs::symlink_metadata(&p)?.is_file(),
                "invalid card file {}",
                p.display()
            );
            files.push(p);
        }
    }
    files.sort();
    Ok(files)
}

fn recover_cards(db: &Connection, dir: &Path, mirror: &mut NamedTempFile) -> Result<usize> {
    let mut count = 0;
    for path in card_files(dir)? {
        require_regular_file(&path)?;
        let raw: Value = serde_json::from_reader(File::open(&path)?)?;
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
    check_sidecars(&db)?;
    check_cards_dir(root)?;
    let dir = root.join("cards");
    let live = live_counts(&db, allow_shrink)?;
    let tmp = NamedTempFile::new_in(root)?;
    let mut conn = connect(tmp.path())?;
    conn.execute_batch(SCHEMA)?;
    let tx = conn.transaction()?;
    let mut mirrors = vec![];
    let mut result = json!({});
    let mut total = 0;
    for (i, table) in TABLES.into_iter().enumerate() {
        let path = table.mirror(root);
        let replayed = match fs::symlink_metadata(&path) {
            Ok(_) => replay(&tx, root, table, 0, None)?,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                ensure!(
                    allow_missing,
                    "missing {}, pass --allow-missing",
                    path.display()
                );
                let mut mirror = NamedTempFile::new_in(root)?;
                let count = if table == Table::Cards {
                    match fs::symlink_metadata(&dir) {
                        Err(e) if e.kind() == ErrorKind::NotFound => 0,
                        Ok(m) if m.is_dir() => recover_cards(&tx, &dir, &mut mirror)?,
                        Ok(_) => anyhow::bail!("{} is not a directory", dir.display()),
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    0
                };
                mirror.as_file().sync_all()?;
                table.set_offset(&tx, mirror.as_file().metadata()?.len())?;
                mirrors.push((mirror, path));
                count
            }
            Err(e) => return Err(e.into()),
        };
        let count = table.count(&tx)?;
        let name = table.name();
        if matches!(&live, Live::Counts { counts, .. } if counts[i] > count) {
            ensure!(
                allow_shrink,
                "refusing to shrink {name}, pass --allow-shrink"
            );
        }
        result[format!("replayed_{name}")] = replayed.into();
        result[name] = count.into();
        total += count;
    }
    if let Live::Counts { failures, dead, .. } = &live {
        ensure!(
            allow_shrink || dead.is_subset(&dead_keys(&tx)?),
            "refusing to drop or change a live DEAD card, tag or match rule, pass --allow-shrink"
        );
        ensure!(
            allow_shrink || failures.is_subset(&failure_keys(&tx)?),
            "refusing to drop or change a live failure, pass --allow-shrink"
        );
    }
    ensure!(
        allow_shrink || !matches!(live, Live::Corrupt) || total > 0,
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
    if let Live::Counts { cards: ids, .. } = &live {
        ensure!(
            allow_shrink || ids.iter().all(|id| keep.contains(&format!("{id}.json"))),
            "refusing to drop a live card, pass --allow-shrink"
        );
    }
    let obsolete: Vec<_> = card_files(&dir)?
        .into_iter()
        .filter(|path| {
            !path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| keep.contains(name))
        })
        .collect();
    ensure!(
        (allow_missing && allow_shrink) || obsolete.iter().all(|path| known_card(&live, path)),
        "refusing to delete standalone cards absent from the live database, pass --allow-missing and --allow-shrink"
    );
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.close().map_err(|(_, e)| e)?;
    tmp.as_file().sync_all()?;
    if matches!(live, Live::Missing) {
        remove_sidecars(root)?;
    }
    for (mirror, path) in mirrors {
        mirror.persist_noclobber(path)?;
    }
    tmp.persist(db)?;
    if !matches!(live, Live::Missing) {
        remove_sidecars(root)?;
    }
    File::open(root)?.sync_all()?;
    for (card, path) in staged {
        card.persist(path)?;
    }
    for path in obsolete {
        fs::remove_file(path)?;
    }
    File::open(dir)?.sync_all()?;
    Ok(result)
}
