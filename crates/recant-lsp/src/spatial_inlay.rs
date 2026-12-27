use crate::analysis::Analysis;
use crate::spatial_model::ChannelOpKind;
use std::collections::BTreeMap;

pub(crate) fn collect(doc: &Analysis, mut push: impl FnMut(usize, String)) {
    let model = &doc.spatial;
    if !model.spatial {
        return;
    }
    for region in &model.regions {
        if region.arch.is_none() && region.at_span.is_none() {
            push(
                region.selection.end,
                format!("@{}", region.effective_arch()),
            );
        }
    }
    let mut routes = BTreeMap::new();
    for ch in &model.channels {
        routes.entry(ch.name.as_str()).or_insert_with(|| ch.route());
    }
    for op in &model.ops {
        if let Some(span) = op.channel_span
            && let Some(name) = op.channel.as_deref()
            && let Some(route) = routes.get(name)
        {
            let label = if op.kind == ChannelOpKind::Commit {
                format!("{route} · horizon")
            } else {
                route.clone()
            };
            push(span.end, label);
        }
    }
}
