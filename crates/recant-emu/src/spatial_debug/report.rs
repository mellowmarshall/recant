use super::{
    Change, ChannelSnapshot, ClusterSnapshot, Event, SnapshotDiff, Stop, StopReason, WatchHit,
};
use crate::profile_flame::markdown_text;
use crate::profile_format::escape_json_str;
use crate::spatial_cluster::{IslandId, SchedulePolicy};
use std::fmt::{Display, Write};

/// One command and its net changes, including zero-distance fence stops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceLeg {
    /// Direction, position and watchpoint evidence.
    pub stop: Stop,
    /// Changes in the direction of execution.
    pub diff: SnapshotDiff,
}

/// Chronological trace of a debugging script. Only selected stops need
/// checkpoints, including when a script revisits the same tick many times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugReport {
    /// Caller-supplied cluster label.
    pub name: String,
    /// Scheduling policy used by the session.
    pub policy: SchedulePolicy,
    /// Commands in execution order.
    pub legs: Vec<TraceLeg>,
}

fn array<T>(items: &[T], render: impl Fn(&T) -> String) -> String {
    format!(
        "[{}]",
        items.iter().map(render).collect::<Vec<_>>().join(",")
    )
}

fn optional(id: Option<u32>) -> String {
    id.map_or_else(|| "null".into(), |n| n.to_string())
}

fn hit_json(hit: &WatchHit) -> String {
    let detail = match hit.event {
        Event::Pc(pc) => format!(r#""event":"Pc","pc":{pc}"#),
        Event::Register { reg, before, after } => {
            format!(r#""event":"Register","reg":{reg},"before":{before},"after":{after}"#)
        }
        Event::Stall(kind) => format!(r#""event":"Stall","condition":"{kind:?}""#),
        Event::Transfer(kind, word) => format!(r#""event":"{kind:?}","word":{word}"#),
        Event::Commit(word) => format!(r#""event":"Commit","word":{word}"#),
    };
    format!(
        r#"{{"id":{},"island":{},"channel":{},{detail}}}"#,
        hit.id.0,
        hit.island.0,
        optional(hit.channel.map(|c| c.0))
    )
}

fn channel_json(state: &ChannelSnapshot) -> String {
    let ring = &state.fifo;
    let words: Vec<_> = ring.words().collect();
    format!(
        r#"{{"slots":{:?},"head":{},"tail":{},"len":{},"words":{words:?},"stalls":{},"committed":{},"receipts":{:?},"receipt_limit":{}}}"#,
        ring.slots,
        ring.head,
        ring.tail(),
        ring.len,
        state.stalls,
        state.committed(),
        ring.committed,
        ring.receipt_limit
    )
}

fn scalar_json<T: Display>(changes: &[Change<IslandId, T>]) -> String {
    array(changes, |c| {
        format!(
            r#"{{"island":{},"before":{},"after":{}}}"#,
            c.key.0, c.before, c.after
        )
    })
}

fn words_json(changes: &[Change<(IslandId, usize), u32>], key: &str) -> String {
    array(changes, |c| {
        let (island, index) = c.key;
        format!(
            r#"{{"island":{},"{key}":{index},"before":{},"after":{}}}"#,
            island.0, c.before, c.after
        )
    })
}

impl SnapshotDiff {
    /// RFC 8259 object with full physical rings on each changed channel.
    pub fn to_json(&self) -> String {
        let channels = array(&self.channels, |c| {
            format!(
                r#"{{"channel":{},"before":{},"after":{}}}"#,
                c.key.0,
                channel_json(&c.before),
                channel_json(&c.after)
            )
        });
        format!(
            r#"{{"from":{},"to":{},"pcs":{},"branches":{},"halted":{},"registers":{},"parks":{},"memory":{},"channels":{channels}}}"#,
            self.from,
            self.to,
            scalar_json(&self.pcs),
            scalar_json(&self.branches),
            scalar_json(&self.halted),
            words_json(&self.registers, "reg"),
            words_json(&self.parks, "reg"),
            words_json(&self.memory, "address")
        )
    }

    fn markdown(&self) -> String {
        let mut edits = Vec::new();
        for (field, changes) in [("PC", &self.pcs), ("BR", &self.branches)] {
            for c in changes {
                edits.push(format!("I{} {field} {} → {}", c.key.0, c.before, c.after));
            }
        }
        for c in &self.halted {
            edits.push(format!("I{} halted {} → {}", c.key.0, c.before, c.after));
        }
        for (field, changes) in [
            ("r", &self.registers),
            ("park", &self.parks),
            ("RAM", &self.memory),
        ] {
            for c in changes {
                let (island, index) = c.key;
                edits.push(format!(
                    "I{} {field}{index} {} → {}",
                    island.0, c.before, c.after
                ));
            }
        }
        for c in &self.channels {
            let summary = |s: &ChannelSnapshot| {
                let ring = &s.fifo;
                format!(
                    "{:?} (head {}, tail {}, waits {}, receipts {:?})",
                    ring.words().collect::<Vec<_>>(),
                    ring.head,
                    ring.tail(),
                    s.stalls,
                    ring.committed
                )
            };
            edits.push(format!(
                "C{} {} → {}",
                c.key.0,
                summary(&c.before),
                summary(&c.after)
            ));
        }
        if edits.is_empty() {
            "Unchanged".into()
        } else {
            edits.join("<br>")
        }
    }
}

impl TraceLeg {
    fn reason(&self) -> (&'static str, &[WatchHit]) {
        match &self.stop.reason {
            StopReason::StepLimit => ("StepLimit", &[]),
            StopReason::ReachedStart => ("ReachedStart", &[]),
            StopReason::Halted => ("Halted", &[]),
            StopReason::Deadlock => ("Deadlock", &[]),
            StopReason::HorizonFence => ("HorizonFence", &[]),
            StopReason::Hit(hits) => ("Hit", hits),
        }
    }

    fn json(&self) -> String {
        let (reason, hits) = self.reason();
        format!(
            r#"{{"tick":{},"direction":"{:?}","island":{},"channel":{},"reason":"{reason}","hits":{},"diff":{}}}"#,
            self.stop.tick,
            self.stop.direction,
            optional(self.stop.island.map(|i| i.0)),
            optional(self.stop.channel.map(|c| c.0)),
            array(hits, hit_json),
            self.diff.to_json()
        )
    }
}

impl DebugReport {
    /// Begin an empty trace.
    pub fn new(name: impl Into<String>, policy: SchedulePolicy) -> Self {
        Self {
            name: name.into(),
            policy,
            legs: Vec::new(),
        }
    }

    /// Append a stop and the corresponding checkpoint diff.
    ///
    /// # Panics
    /// If the final tick disagrees with the stop or the snapshots are incompatible.
    pub fn record(&mut self, before: &ClusterSnapshot, stop: Stop, after: &ClusterSnapshot) {
        assert_eq!(stop.tick, after.tick);
        self.legs.push(TraceLeg {
            stop,
            diff: before.diff(after),
        });
    }

    /// Deterministic RFC 8259 JSON in command order.
    pub fn to_json(&self) -> String {
        let mut name = String::new();
        escape_json_str(&self.name, &mut name);
        format!(
            r#"{{"name":{name},"policy":"{:?}","legs":{}}}"#,
            self.policy,
            array(&self.legs, TraceLeg::json)
        )
    }

    /// Markdown table of the same stops, hits and state transitions.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "## {} ({:?})\n\n| Ticks | Direction | Stop | State changes |\n|---|---|---|---|\n",
            markdown_text(&self.name),
            self.policy
        );
        for leg in &self.legs {
            let (reason, hits) = leg.reason();
            let mut detail = reason.to_owned();
            for hit in hits {
                let _ = write!(detail, "<br>#{} I{}", hit.id.0, hit.island.0);
                if let Some(c) = hit.channel {
                    let _ = write!(detail, " C{}", c.0);
                }
                let _ = write!(detail, " {:?}", hit.event);
            }
            if hits.is_empty()
                && let Some(c) = leg.stop.channel
            {
                let _ = write!(detail, " C{}", c.0);
            }
            let _ = writeln!(
                out,
                "| {} → {} | {:?} | {detail} | {} |",
                leg.diff.from,
                leg.diff.to,
                leg.stop.direction,
                leg.diff.markdown()
            );
        }
        out
    }
}
