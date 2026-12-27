use super::{Comparison, Scorecard, SpatialError};
use crate::spatial_cluster::{IslandOp, SpatialCoreTopology, canonical_clusters};

#[doc = "Five reproducible workloads. The burst saturates a two-word FIFO.
The mixed-issue fork/join crosses all four physical domains. A final
send and irrevocable consumption follow the reversible horizon prefix."]
pub fn canonical_cases() -> [(&'static str, SpatialCoreTopology); 5] {
    use IslandOp::*;
    let [linear, diamond, mut heterogeneous] = canonical_clusters(false);
    heterogeneous.islands[1].dual_issue = true;
    heterogeneous.islands[3].dual_issue = true;
    let [mut burst, mut horizon, _] = canonical_clusters(true);
    burst.bridges[0].capacity = 2;
    for (reg, target) in [(3, 12), (2, 13), (4, 14), (7, 15)] {
        burst.islands[0].program.push(Send { channel: 10, reg });
        burst.islands[1].program.push(Recv {
            channel: 10,
            reg: target,
        });
    }
    horizon.islands[1].program.push(Send {
        channel: 12,
        reg: 2,
    });
    horizon.islands[2].allows_horizon = true;
    horizon.islands[2].program.push(Commit { channel: 12 });
    [
        ("linear", linear),
        ("diamond", diamond),
        ("burst", burst),
        ("heterogeneous", heterogeneous),
        ("commit-horizon", horizon),
    ]
}

#[doc = "Check both clock families on the same five workloads."]
pub fn canonical_report() -> Result<Scorecard, SpatialError> {
    let mut rows = Vec::new();
    for (name, topology) in canonical_cases() {
        for phases in [4, 8] {
            rows.push(Comparison::run(name, &topology, phases, 100)?);
        }
    }
    Scorecard::new(rows)
}
