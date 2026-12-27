#![doc = "Run the three spatial networks and write the four-island reports to the supplied directory."]

#[path = "spatial_cluster/networks.rs"]
mod networks;

use recant_emu::spatial_cluster::*;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn verify(spec: &SpatialClusterSpec) -> Result<SpatialCluster<'_>, ClusterError> {
    let initial = ClusterState::initial(spec)?;
    let reference = exec_forward(spec, SchedulePolicy::RoundRobin)?;
    for forward in SchedulePolicy::ALL {
        let run = exec_forward(spec, forward)?;
        assert_eq!(run.state(), reference.state());
        assert_eq!(run.profile(), reference.profile());
        for backward in SchedulePolicy::ALL {
            assert_eq!(exec_backward(&run, backward)?, initial);
        }
    }
    let profile = reference.profile();
    let words: u64 = profile.links.values().map(|row| row.sends).sum();
    println!(
        "{} islands, {} instructions, words sent {words}, {} folded stacks, 16/16 restored",
        spec.islands.len(),
        profile.total_steps(),
        profile.to_folded().lines().count()
    );
    Ok(reference)
}

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(std::env::args_os().nth(1).unwrap_or_else(|| ".".into()));
    verify(&networks::linear())?;
    verify(&networks::diamond())?;
    let pipeline = networks::pipeline();
    let run = verify(&pipeline)?;
    let profile = run.profile();
    fs::create_dir_all(&out)?;
    for (ext, contents) in [
        ("json", profile.to_json()),
        ("md", profile.to_markdown()),
        ("folded", profile.to_folded()),
        ("svg", profile.to_flamegraph_svg()),
    ] {
        fs::write(out.join(format!("spatial_cluster.{ext}")), contents)?;
    }
    Ok(())
}
