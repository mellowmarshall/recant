#![doc = "Write both spatial cluster reports to the specified output directory."]

use recant_core_model::spatial_cluster::{
    ClusterReport, Report, canonical_clusters, canonical_report,
};
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1).peekable();
    let backward = args.next_if(|s| s == "--backward").is_some();
    let dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/scratch-core-model-spatial"));
    if args.next().is_some() {
        return Err("usage: spatial_core_cluster [--backward] [directory]".into());
    }
    let report = if backward {
        let mut clusters = Vec::new();
        for dual in [false, true] {
            for topology in canonical_clusters(dual) {
                clusters.push(ClusterReport::for_leg(&topology, 100, true)?);
            }
        }
        Report { clusters }
    } else {
        canonical_report()?
    };
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_core_cluster.json"), report.to_json())?;
    fs::write(dir.join("spatial_core_cluster.md"), report.to_markdown())?;
    Ok(())
}
