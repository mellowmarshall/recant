use super::{
    El, SpatialDashboard, SpatialLink, parse, render_spatial_timeline_svg, render_spatial_topo_svg,
    replay, strict_verify,
};

fn number(element: &El, attr: &str) -> f64 {
    element.attr(attr).unwrap().parse().unwrap()
}

#[test]
fn repeated_demo_has_four_exact_phase_spans() {
    let mut tl = SpatialDashboard::demo().timeline;
    for mut step in tl.steps.clone() {
        step.tick += 12;
        step.time_ps += 3000.0;
        tl.steps.push(step);
    }
    let root = parse(&render_spatial_timeline_svg(&tl).unwrap()).unwrap();
    let spans: Vec<_> = root
        .find("rect")
        .into_iter()
        .filter_map(|r| Some((r.attr("data-phase")?, number(r, "x"), number(r, "width"))))
        .collect();
    assert_eq!(
        spans,
        [
            ("forward", 196.0, 198.33),
            ("reverse", 394.33, 141.67),
            ("forward", 536.0, 198.33),
            ("reverse", 734.33, 141.67),
        ]
    );
    let labels: Vec<_> = root
        .find("text")
        .into_iter()
        .filter_map(|t| matches!(t.text.as_str(), "FORWARD" | "REVERSE").then_some(t.text.as_str()))
        .collect();
    assert_eq!(labels, ["FORWARD", "REVERSE", "FORWARD", "REVERSE"]);
}

#[test]
fn dense_runs_and_large_numeric_labels_fit_the_timeline() {
    let mut tl = SpatialDashboard::demo().timeline;
    tl.channels[0].capacity = u32::MAX;
    let first = u64::MAX - 30;
    tl.steps = (0..31)
        .map(|i| {
            let mut step = tl.steps[if i % 2 == 0 { 0 } else { 11 }].clone();
            step.tick = first + i;
            step.time_ps = i as f64;
            step.channel_occupancies[0].occupancy = u32::MAX;
            step
        })
        .collect();
    let root = parse(&render_spatial_timeline_svg(&tl).unwrap()).unwrap();
    let width = number(&root, "width");
    assert_eq!(
        root.find("rect")
            .iter()
            .filter(|r| r.attr("data-phase").is_some())
            .count(),
        31
    );
    let mut ticks = Vec::new();
    let mut peak = false;
    for t in root.find("text") {
        assert!(!matches!(t.text.as_str(), "FORWARD" | "REVERSE"));
        if t.text == "4294967295/4294967295" {
            assert!(number(t, "x") + 6.5 * t.text.len() as f64 <= width);
            peak = true;
        }
        if let Some(tick) = t.text.strip_prefix('t').and_then(|s| s.parse::<u64>().ok()) {
            let x = number(t, "x");
            assert!(x + 4.0 * t.text.len() as f64 <= width);
            ticks.push((tick, x));
        }
    }
    assert!(peak);
    assert_eq!(ticks.first().unwrap().0, first);
    assert_eq!(ticks.last().unwrap().0, u64::MAX);
    assert!(ticks.windows(2).all(|w| w[1].1 - w[0].1 >= 168.0));
}

#[test]
fn long_escaped_labels_keep_full_titles_and_bounded_display_text() {
    let mut demo = SpatialDashboard::demo();
    let region = format!("{}<&>", "W".repeat(120));
    let channel = format!("{}<&>", "界".repeat(40));
    replay::rename_ids(&mut demo, &region, &channel);
    demo.topology.regions[0].name.clone_from(&region);
    demo.timeline.regions[0].name.clone_from(&region);
    demo.topology.channels[0].name.clone_from(&channel);
    demo.timeline.channels[0].name.clone_from(&channel);
    demo.topology.channels[0].elem_type.clone_from(&channel);
    let out = demo.render().unwrap();
    strict_verify(&out);
    let topo = parse(&out.topo_svg).unwrap();
    let tl = parse(&out.timeline_svg).unwrap();
    for root in [&topo, &tl] {
        let titles = root.find("title");
        for label in [&region, &channel] {
            assert!(titles.iter().any(|t| t.text.contains(label)));
            assert!(root.find("text").iter().all(|t| !t.text.contains(label)));
        }
        assert!(root.find("text").iter().any(|t| t.text.ends_with('…')));
    }
    assert!(
        topo.find("title")
            .iter()
            .any(|t| t.text == format!("{region} → filter"))
    );
    assert!(
        topo.find("title")
            .iter()
            .any(|t| t.text == format!("Stream<{channel}, 4>"))
    );
    assert!(
        topo.find("text")
            .iter()
            .any(|t| t.text == "WWWWWWWWW… → filter")
    );
    assert!(tl.find("text").iter().any(|t| t.text == "WWWWWWWWWW…"));
    assert!(
        tl.find("text")
            .iter()
            .any(|t| t.text == "界界界界界界界界界…")
    );
}

#[test]
fn skip_and_parallel_labels_clear_cards_badges_and_adjacent_tracks() {
    let mut topo = SpatialDashboard::demo().topology;
    topo.channels[3].has_commit_horizon = true;
    topo.channels[3].link = SpatialLink::HybridBond;
    for (index, copies) in [(0, 7), (3, 2)] {
        for i in 0..copies {
            let mut c = topo.channels[index].clone();
            c.id = format!("{}-{i}", c.id);
            c.name = format!("{}-{i}", c.name);
            c.has_commit_horizon = true;
            c.eoe_conversions = 1;
            topo.channels.push(c);
        }
    }
    let root = parse(&render_spatial_topo_svg(&topo).unwrap()).unwrap();
    let cards: Vec<_> = root
        .find("g")
        .into_iter()
        .filter(|g| g.attr("data-region-id").is_some())
        .map(|g| g.find("rect")[0])
        .collect();
    let bottom = cards
        .iter()
        .map(|r| number(r, "y") + number(r, "height"))
        .fold(0.0, f64::max);
    let mut adjacent = Vec::new();
    let mut skip = Vec::new();
    for edge in root
        .find("g")
        .into_iter()
        .filter(|g| g.attr("data-from") == Some("producer"))
    {
        let label = edge.find("text")[0];
        let y = number(label, "y");
        if edge.attr("data-to") == Some("accumulator") {
            let badge = edge
                .find("g")
                .into_iter()
                .find(|g| g.attr("data-commit-badge").is_some())
                .unwrap();
            assert!(number(badge.find("rect")[0], "y") > bottom + 8.0);
            let accents = edge.find("line");
            assert_eq!(accents.len(), 2);
            for accent in accents {
                assert_eq!(number(accent, "y1"), number(accent, "y2"));
                assert_eq!(number(accent, "x2") - number(accent, "x1"), 14.0);
            }
            skip.push(y);
        } else {
            let card = cards[0];
            let path = edge.find("path")[0].attr("d").unwrap();
            let port: f64 = path
                .split_whitespace()
                .nth(1)
                .unwrap()
                .split_once(',')
                .unwrap()
                .1
                .parse()
                .unwrap();
            assert!((8.0..=number(card, "height") - 8.0).contains(&(port - number(card, "y"))));
            assert!(number(label, "x") - number(card, "x") - number(card, "width") >= 90.0);
            adjacent.push(y);
        }
    }
    assert_eq!(adjacent.len(), 8);
    assert_eq!(skip.len(), 3);
    for tracks in [adjacent, skip] {
        assert!(tracks.windows(2).all(|w| w[1] - w[0] >= 84.0));
    }
}

#[test]
fn first_skip_badge_and_curve_clear_the_lowest_card_even_across_rows() {
    let mut topo = SpatialDashboard::demo().topology;
    topo.channels[3].has_commit_horizon = true;
    for extra_row in [false, true] {
        if extra_row {
            let mut isolated = topo.regions[0].clone();
            isolated.id = "spare".into();
            isolated.name = "Spare".into();
            topo.regions.push(isolated);
        }
        let root = parse(&render_spatial_topo_svg(&topo).unwrap()).unwrap();
        let groups = root.find("g");
        let bottom = groups
            .iter()
            .filter(|g| g.attr("data-region-id").is_some())
            .map(|g| {
                let card = g.find("rect")[0];
                number(card, "y") + number(card, "height")
            })
            .fold(0.0, f64::max);
        let edge = groups
            .iter()
            .find(|g| g.attr("data-channel-id") == Some("ch_wire_ctrl"))
            .unwrap();
        let badge = edge
            .find("g")
            .into_iter()
            .find(|g| g.attr("data-commit-badge").is_some())
            .unwrap();
        assert!(number(badge.find("rect")[0], "y") >= bottom + 12.0);
        let curve: Vec<_> = edge.find("path")[0]
            .attr("d")
            .unwrap()
            .split_whitespace()
            .collect();
        let y1: f64 = curve[7].parse().unwrap();
        let [cy1, cy2, y2] =
            [9, 10, 11].map(|i| curve[i].split_once(',').unwrap().1.parse::<f64>().unwrap());
        assert!(y1.min(y2) > bottom);
        let mid = (y1 + 3.0 * cy1 + 3.0 * cy2 + y2) / 8.0;
        assert_eq!(number(edge.find("text")[0], "y"), mid - 10.0);
    }
}
