use crate::guard::{self, Update};
use crate::normalize::{canonical, pretty, text};
use crate::schema::{self, SCHEMA, TABLES, Table, card_id, now, unpack};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::{NamedTempFile, TempPath};

pub(crate) fn require_regular_file(path: &Path) -> Result<fs::Metadata> {
    let lmeta = fs::symlink_metadata(path)
        .with_context(|| format!("required mirror {} missing, run rebuild", path.display()))?;
    ensure!(
        lmeta.is_file(),
        "{} is not a regular file, run rebuild",
        path.display()
    );
    let meta = fs::metadata(path)
        .with_context(|| format!("required mirror {} missing, run rebuild", path.display()))?;
    ensure!(
        meta.is_file(),
        "{} is not a regular file, run rebuild",
        path.display()
    );
    Ok(meta)
}

pub(crate) fn check_sidecars(db_path: &Path) -> Result<()> {
    let (Some(dir), Some(name)) = (
        db_path.parent(),
        db_path.file_name().and_then(|n| n.to_str()),
    ) else {
        return Ok(());
    };
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = dir.join(format!("{name}{suffix}"));
        match fs::symlink_metadata(&sidecar) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(_) => {
                require_regular_file(&sidecar)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(crate) fn check_cards_dir(root: &Path) -> Result<()> {
    let dir = root.join("cards");
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(meta) if meta.is_dir() => {
            for entry in fs::read_dir(&dir)? {
                let p = entry?.path();
                if p.extension().is_some_and(|e| e == "json") {
                    require_regular_file(&p)?;
                }
            }
            Ok(())
        }
        Ok(_) => anyhow::bail!("{} is not a directory, run rebuild", dir.display()),
        Err(e) => Err(e.into()),
    }
}

pub fn lock(root: &Path, create: bool) -> Result<File> {
    if create {
        fs::create_dir_all(root)?;
    }
    let path = root.join(".lab.lock");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Ok(_) => {
            require_regular_file(&path)?;
        }
        Err(e) => return Err(e.into()),
    }
    let lock = OpenOptions::new().create(true).append(true).open(&path)?;
    lock.lock()?;
    Ok(lock)
}

pub fn connect(path: &Path) -> Result<Connection> {
    check_sidecars(path)?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
    Ok(conn)
}

pub fn remove_sidecars(root: &Path) -> Result<()> {
    for name in ["lab.db-wal", "lab.db-shm", "lab.db-journal"] {
        match fs::remove_file(root.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn init(root: &Path) -> Result<()> {
    for table in TABLES {
        let path = table.mirror(root);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(meta) if meta.is_file() && meta.len() == 0 => {}
            Ok(meta) if !meta.is_file() => {
                anyhow::bail!("{} is not a regular file, run rebuild", path.display());
            }
            Ok(_) => anyhow::bail!("lab.db missing with populated mirrors, run rebuild"),
            Err(e) => return Err(e.into()),
        }
    }
    check_sidecars(&root.join("lab.db"))?;
    check_cards_dir(root)?;
    let db = NamedTempFile::new_in(root)?;
    {
        let conn = connect(db.path())?;
        conn.execute_batch(SCHEMA)?;
        for table in TABLES {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(table.mirror(root))?
                .sync_all()?;
            table.set_offset(&conn, 0)?;
        }
        fs::create_dir_all(root.join("cards"))?;
    }
    remove_sidecars(root)?;
    db.persist_noclobber(root.join("lab.db"))?;
    File::open(root)?.sync_all()?;
    Ok(())
}

pub fn replay(
    conn: &Connection,
    root: &Path,
    table: Table,
    start: u64,
    mut restore_cards: Option<&mut BTreeMap<String, Value>>,
) -> Result<usize> {
    let path = table.mirror(root);
    require_regular_file(&path)?;
    let mut reader = BufReader::new(File::open(&path)?);
    if start > 0 {
        reader.seek(SeekFrom::Start(start - 1))?;
        ensure!(
            reader.fill_buf()?.first() == Some(&b'\n'),
            "{} truncated or invalid offset, run rebuild",
            path.display()
        );
        reader.consume(1);
    }
    let mut line = String::new();
    let mut count = 0;
    let stamp = now(conn)?;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        ensure!(
            line.ends_with('\n'),
            "{} torn tail, run rebuild",
            path.display()
        );
        if line.trim().is_empty() {
            continue;
        }
        let raw: Value = serde_json::from_str(&line)
            .with_context(|| format!("invalid {} record after offset {start}", table.name()))?;
        let row = table.normalize(&raw, &stamp, true)?;
        table.put(conn, &row)?;
        if table == Table::Cards
            && let Some(cards) = restore_cards.as_deref_mut()
        {
            cards.insert(card_id(&row)?.to_owned(), row);
        }
        count += 1;
    }
    table.set_offset(conn, reader.stream_position()?)?;
    Ok(count)
}

fn reconcile(root: &Path, conn: &mut Connection) -> Result<()> {
    check_cards_dir(root)?;
    let tx = conn.transaction()?;
    let mut pending = vec![];
    for table in TABLES {
        let path = table.mirror(root);
        ensure!(
            tx.table_exists(None, table.name())?,
            "missing {} table, run rebuild",
            table.name()
        );
        let meta = require_regular_file(&path)?;
        File::open(&path).with_context(|| {
            format!("required mirror {} unreadable, run rebuild", path.display())
        })?;
        let offset = table.offset(&tx)?;
        let start = offset.unwrap_or(0);
        ensure!(
            meta.len() >= start && (meta.len() > 0 || table.count(&tx)? == 0),
            "{} truncated or invalid, run rebuild",
            path.display()
        );
        if meta.len() > start || offset.is_none() {
            pending.push((table, start));
        }
    }
    let mut cards = BTreeMap::new();
    for (table, start) in pending {
        replay(&tx, root, table, start, Some(&mut cards))?;
    }
    for row in cards.values() {
        write_card(&root.join("cards"), row)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn stage_card(dir: &Path, row: &Value) -> Result<(TempPath, PathBuf)> {
    let target = dir.join(format!("{}.json", card_id(row)?));
    ensure!(!target.is_dir(), "card destination is a directory");
    let mut tmp = NamedTempFile::new_in(dir)?;
    writeln!(tmp, "{}", pretty(&unpack(row)?)?)?;
    tmp.as_file().sync_all()?;
    Ok((tmp.into_temp_path(), target))
}

fn write_card(dir: &Path, row: &Value) -> Result<()> {
    fs::create_dir_all(dir)?;
    let (tmp, path) = stage_card(dir, row)?;
    tmp.persist(path)?;
    Ok(())
}

pub struct Store<'a> {
    pub root: &'a Path,
    pub conn: Connection,
    _lock: File,
}

pub struct Change {
    pub table: Table,
    pub row: Value,
    pub changed: bool,
    pub preserved: bool,
}

impl Change {
    pub fn result(&self, root: &Path) -> Value {
        let mut result = json!({"changed":self.changed,"preserved":self.preserved});
        let key = match self.table {
            Table::Runs => "run",
            Table::Cards => "card",
            Table::Edges => "edge",
        };
        result[key] = self.row.clone();
        if self.table == Table::Cards {
            result["card_path"] = json!(
                root.join("cards")
                    .join(format!("{}.json", text(&self.row, "card_id")))
            );
        }
        result
    }
}

fn check_clean_cold_root(root: &Path) -> Result<()> {
    for table in TABLES {
        let path = table.mirror(root);
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(meta)
                if meta.is_file()
                    && meta.len() == 0
                    && fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == 0)
                    && File::open(&path).is_ok() => {}
            _ => anyhow::bail!(
                "lab.db missing with populated or unreadable {}, run recant-lab rebuild",
                path.display()
            ),
        }
    }
    for sidecar in ["lab.db-wal", "lab.db-shm", "lab.db-journal"] {
        let path = root.join(sidecar);
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => anyhow::bail!("lab.db missing with orphaned {sidecar}, run recant-lab rebuild"),
        }
    }
    let cards = root.join("cards");
    match cards.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(meta) if meta.is_dir() => {
            for entry in fs::read_dir(&cards)
                .context("lab.db missing with unreadable cards/, run recant-lab rebuild")?
            {
                if entry?.path().extension().is_some_and(|e| e == "json") {
                    anyhow::bail!(
                        "lab.db missing with populated cards/*.json, run recant-lab rebuild"
                    );
                }
            }
            Ok(())
        }
        _ => anyhow::bail!(
            "lab.db missing with invalid or unreadable cards/, run recant-lab rebuild"
        ),
    }
}

fn check_db_file(db: &Path, create: bool) -> Result<bool> {
    match fs::symlink_metadata(db) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            ensure!(create, "lab.db missing, run init or rebuild");
            Ok(false)
        }
        Ok(_) => {
            require_regular_file(db)?;
            Ok(true)
        }
        Err(e) => Err(e.into()),
    }
}

impl<'a> Store<'a> {
    pub fn open(root: &'a Path, create: bool) -> Result<Self> {
        Self::open_inner(root, create, false)
    }

    pub fn open_strict(root: &'a Path, create: bool) -> Result<Self> {
        Self::open_inner(root, create, true)
    }

    fn open_inner(root: &'a Path, create: bool, strict: bool) -> Result<Self> {
        let db = root.join("lab.db");
        check_db_file(&db, create)?;
        let lock = lock(root, create)?;
        if !check_db_file(&db, create)? {
            if strict {
                check_clean_cold_root(root)?;
            }
            init(root)?;
        }
        let mut conn = connect(&db)?;
        if !conn.table_exists(None, "store_meta")? {
            ensure!(create, "missing store_meta table, run init or rebuild");
            for t in TABLES {
                t.count(&conn)?;
            }
            conn.execute_batch(
                "CREATE TABLE store_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
            )?;
        }
        reconcile(root, &mut conn)?;
        if create {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        Ok(Self {
            root,
            conn,
            _lock: lock,
        })
    }

    pub fn info(&self) -> Value {
        json!({"root":self.root,"db_path":self.root.join("lab.db"),
         "runs_jsonl":Table::Runs.mirror(self.root),"cards_jsonl":Table::Cards.mirror(self.root),
         "edges_jsonl":Table::Edges.mirror(self.root),"cards_dir":self.root.join("cards")})
    }

    pub fn prepare(&self, table: Table, mut raw: Value, update: Update<'_>) -> Result<Change> {
        ensure!(raw.is_object(), "expected object");
        let existing = table.existing(&self.conn, &raw)?;
        if let Some(old) = &existing
            && table == Table::Cards
        {
            guard::merge_card(old, &mut raw);
        }
        let mut row = table.normalize(&raw, &now(&self.conn)?, false)?;
        let mut changed = true;
        let mut preserved = false;
        if let Some(old) = existing {
            if update.preserve {
                row = old;
                changed = false;
                preserved = true;
            } else {
                guard::check(table, &old, &mut row, update)?;
                changed = row
                    .as_object()
                    .unwrap()
                    .iter()
                    .any(|(k, v)| k != table.stamp() && old[k] != *v);
            }
        }
        Ok(Change {
            table,
            row,
            changed,
            preserved,
        })
    }

    pub fn log(&mut self, table: Table, raw: Value, update: Update<'_>) -> Result<Value> {
        let change = self.prepare(table, raw, update)?;
        self.apply(std::slice::from_ref(&change))?;
        Ok(change.result(self.root))
    }

    pub fn apply(&mut self, changes: &[Change]) -> Result<()> {
        let mut offsets = vec![];
        for table in TABLES {
            let mut file = None;
            for change in changes.iter().filter(|c| c.table == table && c.changed) {
                if file.is_none() {
                    let mirror = table.mirror(self.root);
                    require_regular_file(&mirror)?;
                    file = Some(OpenOptions::new().append(true).open(&mirror)?);
                }
                writeln!(file.as_mut().unwrap(), "{}", canonical(&change.row)?)?;
            }
            if let Some(mut file) = file {
                file.sync_all()?;
                offsets.push((table, file.stream_position()?));
            }
        }
        let tx = self.conn.transaction()?;
        for change in changes {
            if change.table == Table::Cards {
                let dir = self.root.join("cards");
                if change.changed
                    || !dir
                        .join(format!("{}.json", card_id(&change.row)?))
                        .try_exists()?
                {
                    write_card(&dir, &change.row)?;
                }
            }
            if change.changed {
                change.table.put(&tx, &change.row)?;
            }
        }
        for (t, offset) in offsets {
            t.set_offset(&tx, offset)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn export(&self, dir: &Path) -> Result<Value> {
        let mut cards = self.conn.prepare("SELECT * FROM cards ORDER BY card_id")?;
        fs::create_dir_all(dir)?;
        let mut count = 0;
        for card in cards.query_map([], schema::record)? {
            write_card(dir, &card?)?;
            count += 1;
        }
        Ok(json!({"cards_dir":dir,"cards":count}))
    }
}
