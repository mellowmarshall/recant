use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::spatial_model::{ChannelInfo, ChannelOpKind, RegionInfo};
use recant_ast::span::Span;
use std::collections::BTreeMap;

#[derive(Default)]
struct Counts {
    sends: usize,
    recvs: usize,
    commits: usize,
}

pub(crate) fn collect(doc: &Analysis, mut push: impl FnMut(Span, String, Json)) {
    let model = &doc.spatial;
    if !model.spatial {
        return;
    }
    let mut counts = BTreeMap::<_, Counts>::new();
    for op in &model.ops {
        let Some(name) = op.channel.as_deref() else {
            continue;
        };
        let count = counts.entry(name).or_default();
        match op.kind {
            ChannelOpKind::Send | ChannelOpKind::Unsend => count.sends += 1,
            ChannelOpKind::Recv | ChannelOpKind::Unrecv => count.recvs += 1,
            ChannelOpKind::Commit => count.commits += 1,
        }
    }
    let mut incident = BTreeMap::new();
    for ch in &model.channels {
        if let Some(from) = ch.from.as_deref() {
            *incident.entry(from).or_default() += 1;
        }
        if ch.to != ch.from
            && let Some(to) = ch.to.as_deref()
        {
            *incident.entry(to).or_default() += 1;
        }
        let (title, data) = channel(ch, counts.entry(ch.name.as_str()).or_default());
        push(ch.selection, title, data);
    }
    for item in &model.regions {
        let count = incident.get(item.name.as_str()).copied().unwrap_or(0);
        let (title, data) = region(item, count);
        push(item.selection, title, data);
    }
}

fn region(item: &RegionInfo, channels: usize) -> (String, Json) {
    let arch = item.effective_arch();
    let state = item.state.len();
    let procs = item.procedures.len();
    let title = format!("@{arch} · {state} state · {procs} procs · {channels} channels");
    let data = object([
        ("kind", string("region")),
        ("region", string(&item.name)),
        ("arch", string(arch)),
        ("stateCount", number(state)),
        ("procCount", number(procs)),
        ("channelCount", number(channels)),
    ]);
    (title, data)
}

fn channel(ch: &ChannelInfo, counts: &Counts) -> (String, Json) {
    let reversible = counts.commits == 0;
    let status = if reversible {
        "reversible"
    } else {
        "commit horizon"
    };
    let title = format!(
        "{} · {} send / {} recv · {status}",
        ch.route(),
        counts.sends,
        counts.recvs
    );
    let data = object([
        ("kind", string("channel")),
        ("channel", string(&ch.name)),
        ("from", ch.from.as_deref().map_or(Json::Null, string)),
        ("to", ch.to.as_deref().map_or(Json::Null, string)),
        ("link", string(ch.effective_link())),
        ("capacity", ch.capacity.map_or(Json::Null, number)),
        ("sends", number(counts.sends)),
        ("recvs", number(counts.recvs)),
        ("commits", number(counts.commits)),
        ("reversible", Json::Bool(reversible)),
    ]);
    (title, data)
}
