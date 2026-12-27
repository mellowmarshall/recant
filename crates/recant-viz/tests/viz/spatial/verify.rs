use crate::signoff::strict_json::{Json, parse_strict, same};
use crate::xml::{El, parse};
use recant_viz::spatial_dashboard::SpatialDashboardOutput;
use recant_viz::spatial_live::LiveSpatialCapture;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn strict_verify(out: &SpatialDashboardOutput) {
    verify(
        &out.html,
        &out.json,
        &out.topo_svg,
        &out.timeline_svg,
        "",
        "",
    );
}

pub(super) fn strict_live(out: &LiveSpatialCapture, flame: &str, profile: &str) {
    let page = &out.dashboard_html;
    for svg in [&out.topology_svg, &out.timeline_svg, flame] {
        assert!(page.contains(svg));
    }
    let stripped = page.replace(r#"xmlns="http://www.w3.org/2000/svg""#, "");
    for forbidden in [
        "http:",
        "https:",
        "<script",
        "src=",
        "href=",
        "url(",
        "@font-face",
        "-0.0",
    ] {
        assert!(!stripped.contains(forbidden), "unexpected {forbidden}");
    }
    assert!(!out.summary_json.contains(['<', '>', '&']));
    assert!(out.summary_json.contains("[I] UNCALIBRATED"));
    assert!(out.summary_json.contains(r#""execution":{"policy":"#));
    assert!(
        out.summary_json
            .contains(&format!(r#""restored":{}"#, out.restored))
    );
    verify(
        page,
        &out.summary_json,
        &out.topology_svg,
        &out.timeline_svg,
        flame,
        profile,
    );
}

fn parse_xml(doc: &str, allow_flame_entities: bool) -> El {
    if allow_flame_entities {
        let norm = doc.replace("&apos;", "&#39;").replace("&#183;", "·");
        parse(&norm).unwrap()
    } else {
        parse(doc).unwrap()
    }
}

fn all_els(root: &El) -> Vec<&El> {
    let mut out = Vec::new();
    root.walk(None, &mut out);
    out.into_iter().map(|(e, _)| e).collect()
}

fn find_series<'a>(root: &'a El, series: &str, index: usize) -> &'a El {
    let idx = index.to_string();
    all_els(root)
        .into_iter()
        .find(|e| e.attr("data-series") == Some(series) && e.attr("data-index") == Some(&idx))
        .unwrap_or_else(|| panic!("missing data-series={series:?} data-index={idx}"))
}

fn columns(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

fn verify(html: &str, json: &str, topo: &str, timeline: &str, flame: &str, profile: &str) {
    assert!(!json.contains("-0.0"), "negative zero in JSON");
    assert!(!topo.contains("-0.0"), "negative zero in topo SVG");
    assert!(!timeline.contains("-0.0"), "negative zero in timeline SVG");
    let page = parse_xml(html, !flame.is_empty());
    assert_eq!(page.find("template")[0].text, json);
    let data = parse_strict(json).unwrap();
    assert_eq!(data.get("schema").as_str(), "recant.viz.spatial.v1");
    assert_eq!(data.get("note").as_str(), page.find("p")[0].text);
    let prov = data.get("provenance").as_str();
    let prov_el = page
        .find("strong")
        .into_iter()
        .find(|e| e.attr("class") == Some("prov"))
        .unwrap();
    assert_eq!(prov_el.text, prov);
    let (a, b) = (parse_xml(topo, false), parse_xml(timeline, false));
    assert_eq!(page.find("svg").len(), 2 + usize::from(!flame.is_empty()));
    if !flame.is_empty() {
        let fl = parse_xml(flame, true);
        assert_eq!(
            (fl.name.as_str(), fl.attr("xmlns")),
            ("svg", a.attr("xmlns"))
        );
        let cp = data.get("cluster_profile");
        assert_eq!(cp, &parse_strict(profile).unwrap());
        assert_eq!(cp.get("model").as_str(), "[I] UNCALIBRATED");
        assert!(flame.contains("stack_path="));
    } else {
        assert!(data.opt("cluster_profile").is_none());
    }
    for root in [&a, &b] {
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
        assert_eq!(root.attr("data-provenance"), Some(prov));
        for el in all_els(root) {
            if el.attr("data-series").is_some() {
                assert!(el.attr("data-index").is_some() && el.attr("data-source").is_some());
            }
        }
    }
    for (i, r) in data
        .get("topology")
        .get("regions")
        .as_arr()
        .iter()
        .enumerate()
    {
        let node = find_series(&a, "region-clock-ps", i);
        assert_eq!(node.attr("data-region-id"), Some(r.get("id").as_str()));
        assert_eq!(node.attr("data-region-name"), Some(r.get("name").as_str()));
        assert_eq!(node.attr("data-arch"), Some(r.get("arch").as_str()));
        same(
            node.attr("data-source").unwrap(),
            r.get("clock_ps").as_f64(),
        );
        let words = find_series(&a, "region-local-words", i);
        same(
            words.attr("data-source").unwrap(),
            r.get("local_words").as_f64(),
        );
    }
    for (i, c) in data
        .get("topology")
        .get("channels")
        .as_arr()
        .iter()
        .enumerate()
    {
        let ch = find_series(&a, "channel-pj-per-word", i);
        assert_eq!(ch.attr("data-channel-id"), Some(c.get("id").as_str()));
        assert_eq!(ch.attr("data-from"), Some(c.get("src").as_str()));
        assert_eq!(ch.attr("data-to"), Some(c.get("dst").as_str()));
        assert_eq!(ch.attr("data-link"), Some(c.get("link").as_str()));
        same(
            ch.attr("data-source").unwrap(),
            c.get("pj_per_word").as_f64(),
        );
        let cap = find_series(&a, "channel-capacity", i);
        let stream = format!(
            "Stream<{}, {}>",
            c.get("elem_type").as_str(),
            c.get("capacity").as_u64()
        );
        assert!(ch.find("title")[0].text.contains(&stream));
        let mut visible = stream.clone();
        if columns(&stream) > 25 {
            while columns(&visible) > 23 {
                visible.pop();
            }
            visible.push('…');
        }
        assert_eq!(cap.text, visible);
        same(cap.attr("data-source").unwrap(), c.get("capacity").as_f64());
        let eoe = find_series(&a, "channel-eoe", i);
        same(
            eoe.attr("data-source").unwrap(),
            c.get("eoe_conversions").as_f64(),
        );
        let has_badge = all_els(ch)
            .into_iter()
            .any(|e| e.attr("data-commit-badge") == Some("true"));
        assert_eq!(has_badge, c.get("has_commit_horizon").as_bool());
    }
    let steps = data.get("timeline").get("steps").as_arr();
    for (i, st) in steps.iter().enumerate() {
        let tick_el = find_series(&b, "step-time-ps", i);
        assert_eq!(
            tick_el.attr("data-tick").unwrap().parse::<u64>().unwrap(),
            st.get("tick").as_u64()
        );
        same(
            tick_el.attr("data-source").unwrap(),
            st.get("time_ps").as_f64(),
        );
        let idx_s = i.to_string();
        let rects: Vec<&El> = b
            .find("rect")
            .into_iter()
            .filter(|e| e.attr("data-index") == Some(&idx_s))
            .collect();
        for ev in st.get("region_events").as_arr() {
            let want_series = format!("region-op-{}", ev.get("region_id").as_str());
            let tile = rects
                .iter()
                .copied()
                .find(|e| e.attr("data-series") == Some(&want_series))
                .unwrap();
            assert_eq!(tile.attr("data-op"), Some(ev.get("op").as_str()));
            assert_eq!(
                tile.attr("data-direction"),
                Some(st.get("direction").as_str())
            );
            assert_eq!(
                tile.attr("data-tick").unwrap().parse::<u64>().unwrap(),
                st.get("tick").as_u64()
            );
            let cid = ev.get("channel_id");
            let cid_str = if cid.is_null() { "" } else { cid.as_str() };
            assert_eq!(tile.attr("data-channel-id"), Some(cid_str));
            if !cid_str.is_empty() {
                assert!(
                    tile.find("title")[0]
                        .text
                        .ends_with(&format!(" · {cid_str}"))
                );
            }
        }
        let circles: Vec<&El> = b
            .find("circle")
            .into_iter()
            .filter(|e| e.attr("data-index") == Some(&idx_s))
            .collect();
        for occ in st.get("channel_occupancies").as_arr() {
            let want_series = format!("fifo-occ-{}", occ.get("channel_id").as_str());
            let dot = circles
                .iter()
                .copied()
                .find(|e| e.attr("data-series") == Some(&want_series))
                .unwrap();
            same(
                dot.attr("data-source").unwrap(),
                occ.get("occupancy").as_f64(),
            );
            let want_stalled = if occ.get("stalled").as_bool() {
                "true"
            } else {
                "false"
            };
            assert_eq!(dot.attr("data-stalled"), Some(want_stalled));
        }
    }
    let cons = data.get("timeline").get("conservation");
    let badge = find_series(&b, "conservation-residual-pj", 0);
    same(
        badge.attr("data-source").unwrap(),
        cons.get("residual_pj").as_f64(),
    );
    assert_eq!(
        badge.attr("data-zero-residual"),
        Some(if cons.get("zero_residual").as_bool() {
            "true"
        } else {
            "false"
        })
    );
    assert_eq!(
        badge.attr("data-bit-conserved"),
        Some(if cons.get("bit_conserved").as_bool() {
            "true"
        } else {
            "false"
        })
    );
    if let Some(meta) = data.opt("execution") {
        verify_execution(&data, meta, steps, cons);
    }
}

fn verify_execution(data: &Json, meta: &Json, steps: &[Json], cons: &Json) {
    let edges: BTreeMap<&str, &Json> = data
        .get("topology")
        .get("channels")
        .as_arr()
        .iter()
        .map(|ch| (ch.get("id").as_str(), ch))
        .collect();
    let initial: BTreeMap<&str, i64> = meta
        .get("initial_occupancies")
        .as_obj()
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_u64() as i64))
        .collect();
    assert_eq!(
        initial.keys().copied().collect::<BTreeSet<_>>(),
        edges.keys().copied().collect::<BTreeSet<_>>()
    );
    let mut levels = initial.clone();
    let (mut sent, mut undone, mut committed) = (0u64, 0u64, 0u64);
    let restored = meta.get("restored").as_bool();
    let fwd_ticks = meta.get("forward_ticks").as_u64() as usize;
    assert_eq!(steps.len(), fwd_ticks * if restored { 2 } else { 1 });
    for (tick, step) in steps.iter().enumerate() {
        assert_eq!(step.get("tick").as_u64(), tick as u64);
        let mut delta: BTreeMap<&str, i64> = edges.keys().map(|&k| (k, 0)).collect();
        let mut stalled: BTreeSet<&str> = BTreeSet::new();
        let mut issued = 0u64;
        for ev in step.get("region_events").as_arr() {
            let op = ev.get("op").as_str();
            let cid_val = ev.get("channel_id");
            if !op.ends_with("_stall") {
                issued += 1;
            }
            if op == "compute" {
                assert!(cid_val.is_null());
                continue;
            }
            let cid = cid_val.as_str();
            let edge = edges[cid];
            let owner = if matches!(op, "send" | "unsend" | "send_stall") {
                "src"
            } else {
                "dst"
            };
            assert_eq!(ev.get("region_id").as_str(), edge.get(owner).as_str());
            if op.ends_with("_stall") {
                stalled.insert(cid);
                let full = (op == "send_stall") == (step.get("direction").as_str() == "forward");
                assert_eq!(
                    levels[cid],
                    if full {
                        edge.get("capacity").as_u64() as i64
                    } else {
                        0
                    }
                );
                continue;
            }
            *delta.get_mut(cid).unwrap() += match op {
                "send" | "unrecv" => 1,
                "recv" | "unsend" | "commit" => -1,
                other => panic!("unexpected op {other}"),
            };
            sent += u64::from(op == "send");
            undone += u64::from(op == "unsend");
            committed += u64::from(op == "commit");
            if op == "commit" {
                assert!(edge.get("has_commit_horizon").as_bool());
            }
        }
        assert_eq!(issued, 1);
        let samples = step.get("channel_occupancies").as_arr();
        assert_eq!(samples.len(), edges.len());
        let sample_ids: BTreeSet<&str> = samples
            .iter()
            .map(|o| o.get("channel_id").as_str())
            .collect();
        assert_eq!(sample_ids, edges.keys().copied().collect());
        for sample in samples {
            let cid = sample.get("channel_id").as_str();
            let lvl = levels.get_mut(cid).unwrap();
            *lvl += delta[cid];
            let occ = sample.get("occupancy").as_u64() as i64;
            let cap = edges[cid].get("capacity").as_u64() as i64;
            assert!(*lvl >= 0 && *lvl == occ && occ <= cap);
            assert_eq!(sample.get("stalled").as_bool(), stalled.contains(cid));
        }
    }
    assert_eq!(
        (
            cons.get("forward_tokens").as_u64(),
            cons.get("reverse_tokens").as_u64(),
            cons.get("committed_tokens").as_u64()
        ),
        (sent, undone, committed)
    );
    let total_lvl: i64 = levels.values().sum();
    assert_eq!(cons.get("residual_words").as_u64() as i64, total_lvl);
    assert_eq!(cons.get("residual_pj").as_f64(), 0.0);
    let bit_conserved = cons.get("bit_conserved").as_bool();
    assert_eq!(
        cons.get("zero_residual").as_bool(),
        bit_conserved && sent == undone + committed && total_lvl == 0
    );
    if restored {
        assert!(levels == initial && committed == 0 && sent == undone && bit_conserved);
    }
}
