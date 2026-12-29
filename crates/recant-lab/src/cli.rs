use crate::normalize::{csv, pretty, scalar_text, strings, text};
use crate::query::Filters;
use crate::retry;
use crate::store::Store;
use anyhow::{Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs::File;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Format {
    Brief,
    Json,
}

#[derive(Parser)]
#[command(
    name = "recant-lab",
    about = "SQLite and JSONL research memory and experiment retry gate"
)]
struct Cli {
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,
    #[arg(long, global = true, value_enum)]
    format: Option<Format>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    #[command(about = "Initialize or reconcile a store")]
    Init,
    #[command(about = "Record an experiment and show retry warnings")]
    LogRun(Run),
    #[command(about = "Create or update a WIN, DEAD or HYP card")]
    LogCard(Card),
    #[command(about = "Connect records with a provenance edge")]
    Link {
        #[arg(long)]
        src: String,
        #[arg(long)]
        dst: String,
        #[arg(long)]
        relation: String,
        #[arg(long, default_value = "")]
        notes: String,
    },
    #[command(about = "Check failed runs and DEAD rules. Strict mode exits 2 for a match")]
    CheckRetry {
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long)]
        params: Option<String>,
        #[arg(long)]
        params_file: Option<PathBuf>,
        #[arg(long, default_value = "")]
        tags: String,
        #[arg(long)]
        strict: bool,
    },
    #[command(about = "Find cards, runs and related edges")]
    Query(Filters),
    #[command(about = "Count records and card kinds")]
    Stats,
    #[command(about = "Validate the mirrors and atomically replace the database")]
    Rebuild {
        #[arg(
            long,
            help = "Permit absent mirrors. Also pass --allow-shrink to discard standalone cards absent from the live database"
        )]
        allow_missing: bool,
        #[arg(
            long,
            help = "Permit fewer records, loss of live card IDs or an empty replacement for a corrupt database"
        )]
        allow_shrink: bool,
    },
    #[command(visible_alias = "ingest-program")]
    #[command(about = "Import engine results, reports and program cards")]
    IngestEngines {
        #[arg(long)]
        source_root: Option<PathBuf>,
        #[arg(long)]
        skip_cards: bool,
        #[arg(long)]
        overwrite_manual: bool,
    },
    #[command(about = "Write each card as JSON")]
    ExportCards {
        #[arg(long, alias = "out", alias = "output-dir")]
        out_dir: Option<PathBuf>,
    },
}

#[derive(Args)]
struct Input {
    #[arg(long)]
    json: Option<PathBuf>,
    #[arg(long)]
    domain: Option<String>,
    #[arg(long)]
    tags: Option<String>,
    #[arg(long)]
    thread_link: Option<String>,
    #[arg(long)]
    force: bool,
    #[arg(long, default_value = "")]
    reopen_reason: String,
}

impl Input {
    fn reason(&self) -> Option<&str> {
        self.force.then_some(&self.reopen_reason)
    }
    fn load(&self) -> Result<Value> {
        let mut raw = if let Some(p) = &self.json {
            serde_json::from_reader(File::open(p)?)?
        } else {
            json!({})
        };
        ensure!(raw.is_object(), "input must be an object");
        if let Some(v) = &self.domain {
            raw["domain"] = json!(v);
        }
        if let Some(v) = &self.thread_link {
            raw["thread_link"] = json!(v);
        }
        Ok(raw)
    }
}

#[derive(Args)]
struct Run {
    #[command(flatten)]
    input: Input,
    #[arg(long)]
    run_id: Option<String>,
    #[arg(long)]
    host: Option<String>,
    #[arg(long)]
    git_sha: Option<String>,
    #[arg(long)]
    branch: Option<String>,
    #[arg(long)]
    engine: Option<String>,
    #[arg(long)]
    pdk: Option<String>,
    #[arg(long)]
    corner: Option<String>,
    #[arg(long)]
    params: Option<String>,
    #[arg(long)]
    metrics: Option<String>,
    #[arg(long)]
    verdict: Option<String>,
    #[arg(long)]
    artifact: Vec<String>,
    #[arg(long)]
    notes: Option<String>,
}

fn git(flag: &str) -> String {
    Command::new("git")
        .args(["rev-parse", flag, "HEAD"])
        .output()
        .ok()
        .filter(|x| x.status.success())
        .map(|x| String::from_utf8_lossy(&x.stdout).trim().to_owned())
        .unwrap_or_default()
}

impl Run {
    fn log(self, root: &std::path::Path) -> Result<Value> {
        let mut raw = self.input.load()?;
        for (key, value) in [
            ("run_id", self.run_id),
            ("host", self.host),
            ("git_sha", self.git_sha),
            ("branch", self.branch),
            ("engine", self.engine),
            ("pdk", self.pdk),
            ("corner", self.corner),
            ("verdict", self.verdict),
            ("notes", self.notes),
        ] {
            if let Some(s) = value
                && !s.is_empty()
            {
                raw[key] = s.into();
            }
        }
        if scalar_text(&raw, "host")?.is_empty() {
            raw["host"] = crate::host()?.into();
        }
        for (key, flag) in [("git_sha", "--short=12"), ("branch", "--abbrev-ref")] {
            if scalar_text(&raw, key)?.is_empty() {
                raw[key] = git(flag).into();
            }
        }
        if let Some(s) = self.params {
            raw["params"] = serde_json::from_str(&s)?;
        }
        if let Some(s) = self.metrics {
            raw["metrics"] = serde_json::from_str(&s)?;
        }
        if !self.artifact.is_empty() {
            let mut paths = strings(&raw, "artifact_paths")?;
            paths.extend(self.artifact);
            raw["artifact_paths"] = json!(paths);
        }
        let tags = csv(self.input.tags.as_deref().unwrap_or(""));
        let result = crate::log_run(root, raw, &tags, self.input.reason())?;
        let warnings = &result["warnings"];
        if warnings["blocked"] == true {
            eprintln!(
                "WARNING: {}",
                retry::brief(warnings, text(&result["run"], "domain"))
            );
        }
        Ok(result)
    }
}

#[derive(Args)]
struct Card {
    #[command(flatten)]
    input: Input,
    #[arg(long)]
    card_id: Option<String>,
    #[arg(long)]
    kind: Option<String>,
    #[arg(long)]
    title: Option<String>,
    #[arg(long)]
    summary: Option<String>,
    #[arg(long)]
    measured: Option<String>,
    #[arg(long)]
    root_cause: Option<String>,
    #[arg(long)]
    reopen_condition: Option<String>,
    #[arg(long)]
    evidence: Option<String>,
    #[arg(long)]
    consensus: Option<String>,
    #[arg(long)]
    validity_bounds: Option<String>,
}

impl Card {
    fn log(self, root: &std::path::Path) -> Result<Value> {
        let mut raw = self.input.load()?;
        for (key, value) in [
            ("card_id", self.card_id),
            ("kind", self.kind),
            ("title", self.title),
            ("summary", self.summary),
            ("root_cause", self.root_cause),
            ("reopen_condition", self.reopen_condition),
            ("consensus", self.consensus),
            ("validity_bounds", self.validity_bounds),
        ] {
            if let Some(s) = value {
                raw[key] = s.into();
            }
        }
        if let Some(s) = &self.input.tags {
            raw["tags"] = json!(csv(s));
        }
        if let Some(s) = self.measured {
            raw["measured"] = serde_json::from_str(&s)?;
        }
        if let Some(s) = self.evidence {
            raw["evidence_ids"] = json!(csv(&s));
        }
        crate::log_card(root, raw, self.input.reason())
    }
}

#[doc = "Run a recant-lab command including argv[0]. Return exit status 2 for a strict retry block."]
pub fn run<I, T>(args: I) -> Result<u8>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            e.print()?;
            return Ok(e.exit_code() as u8);
        }
    };
    let root = &cli.root;
    let brief = cli.format != Some(Format::Json);
    let mut code = 0;
    let result = match cli.command {
        Action::Init => crate::init(root)?,
        Action::LogRun(run) => run.log(root)?,
        Action::LogCard(card) => card.log(root)?,
        Action::Link {
            src,
            dst,
            relation,
            notes,
        } => crate::link(
            root,
            json!({"src_id":src,"dst_id":dst,"relation":relation,"notes":notes}),
        )?,
        Action::CheckRetry {
            domain,
            params,
            params_file,
            tags,
            strict,
        } => {
            let params = if let Some(p) = params_file {
                Some(serde_json::from_reader(File::open(p)?)?)
            } else {
                params.as_deref().map(serde_json::from_str).transpose()?
            };
            let result = retry::check(
                &Store::open(root, false)?.conn,
                &domain,
                params.as_ref(),
                &csv(&tags),
                "",
            )?;
            if strict && result["blocked"] == true {
                code = 2;
            }
            if brief {
                println!("{}", retry::brief(&result, &domain));
                return Ok(code);
            }
            result
        }
        Action::Query(filters) => {
            let result = crate::query(root, &filters)?;
            if brief {
                println!("{}", filters.brief(&result));
                return Ok(0);
            }
            result
        }
        Action::Stats => crate::stats(root)?,
        Action::Rebuild {
            allow_missing,
            allow_shrink,
        } => crate::rebuild(root, allow_missing, allow_shrink)?,
        Action::IngestEngines {
            source_root,
            skip_cards,
            overwrite_manual,
        } => crate::ingest(
            root,
            source_root.as_deref().unwrap_or(root),
            !skip_cards,
            overwrite_manual,
        )?,
        Action::ExportCards { out_dir } => {
            crate::export_cards(root, &out_dir.unwrap_or_else(|| root.join("cards")))?
        }
    };
    println!("{}", pretty(&result)?);
    Ok(code)
}
