use recant_viz::spatial_dashboard::SpatialDashboardOutput;
use recant_viz::spatial_live::LiveSpatialCapture;
use std::io::Write;
use std::process::{Command, Stdio};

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

fn verify(html: &str, json: &str, topo: &str, timeline: &str, flame: &str, profile: &str) {
    let script = r#"
import json, math, sys
from xml.etree import ElementTree as ET

def reject(token):
    raise ValueError(token)

def unique(pairs):
    assert len(pairs) == len(dict(pairs)), "duplicate JSON key"
    return dict(pairs)

def same(a, b):
    assert math.isfinite(float(a)) and float(a).hex() == float(b).hex(), (a, b)

html, raw, topo_svg, tl_svg, flame, profile = sys.stdin.buffer.read().decode().split('\0')
assert "-0.0" not in raw, "negative zero in JSON"
assert "-0.0" not in topo_svg, "negative zero in topo SVG"
assert "-0.0" not in tl_svg, "negative zero in timeline SVG"
page = ET.fromstring(html)
assert page.find('.//template').text == raw
data = json.loads(raw, parse_constant=reject, object_pairs_hook=unique)
json.dumps(data, allow_nan=False)
assert data['schema'] == 'recant.viz.spatial.v1'
assert data['note'] == page.find('.//p').text
assert page.find(".//strong[@class='prov']").text == data['provenance']
a, b = ET.fromstring(topo_svg), ET.fromstring(tl_svg)
assert len(page.findall('.//{*}svg')) == 2 + bool(flame)
if flame:
    assert ET.fromstring(flame).tag == a.tag
    assert data['cluster_profile'] == json.loads(profile)
    assert data['cluster_profile']['model'] == '[I] UNCALIBRATED'
    assert 'stack_path=' in flame
else:
    assert 'cluster_profile' not in data
assert a.tag == b.tag == '{http://www.w3.org/2000/svg}svg'
assert a.get('data-provenance') == data['provenance']
assert b.get('data-provenance') == data['provenance']
for root in (a, b):
    for el in root.findall('.//*[@data-series]'):
        assert {'data-index', 'data-source'} <= el.attrib.keys()
for i, r in enumerate(data['topology']['regions']):
    node = a.find(f".//*[@data-series='region-clock-ps'][@data-index='{i}']")
    assert node.get('data-region-id') == r['id']
    assert node.get('data-region-name') == r['name']
    assert node.get('data-arch') == r['arch']
    same(node.get('data-source'), r['clock_ps'])
    words = a.find(f".//*[@data-series='region-local-words'][@data-index='{i}']")
    same(words.get('data-source'), r['local_words'])
for i, c in enumerate(data['topology']['channels']):
    ch = a.find(f".//*[@data-series='channel-pj-per-word'][@data-index='{i}']")
    assert ch.get('data-channel-id') == c['id']
    assert ch.get('data-from') == c['src']
    assert ch.get('data-to') == c['dst']
    assert ch.get('data-link') == c['link']
    same(ch.get('data-source'), c['pj_per_word'])
    cap = a.find(f".//*[@data-series='channel-capacity'][@data-index='{i}']")
    stream = f"Stream<{c['elem_type']}, {c['capacity']}>"
    assert stream in ch.find('{*}title').text
    def columns(text):
        return sum(1 if c.isascii() else 2 for c in text)
    visible = stream
    if columns(stream) > 25:
        while columns(visible) > 23:
            visible = visible[:-1]
        visible += '…'
    assert cap.text == visible
    same(cap.get('data-source'), c['capacity'])
    eoe = a.find(f".//*[@data-series='channel-eoe'][@data-index='{i}']")
    same(eoe.get('data-source'), c['eoe_conversions'])
    commit_badge = ch.find(".//*[@data-commit-badge='true']")
    if c['has_commit_horizon']:
        assert commit_badge is not None
    else:
        assert commit_badge is None
for i, st in enumerate(data['timeline']['steps']):
    tick_el = b.find(f".//*[@data-series='step-time-ps'][@data-index='{i}']")
    assert int(tick_el.get('data-tick')) == st['tick']
    same(tick_el.get('data-source'), st['time_ps'])
    for ev in st["region_events"]:
        tile = next(e for e in b.findall(f".//{{*}}rect[@data-index='{i}']")
                    if e.get("data-series") == "region-op-" + ev["region_id"])
        assert tile.get("data-op") == ev["op"]
        assert tile.get("data-direction") == st["direction"]
        assert int(tile.get("data-tick")) == st["tick"]
        assert tile.get("data-channel-id") == (ev["channel_id"] or "")
        if ev["channel_id"]:
            assert tile.find("{*}title").text.endswith(" · " + ev["channel_id"])
    for occ in st['channel_occupancies']:
        dot = next(e for e in b.findall(f".//{{*}}circle[@data-index='{i}']")
                   if e.get("data-series") == "fifo-occ-" + occ["channel_id"])
        same(dot.get('data-source'), occ['occupancy'])
        assert dot.get('data-stalled') == ('true' if occ['stalled'] else 'false')
cons = data['timeline']['conservation']
badge = b.find(".//*[@data-series='conservation-residual-pj'][@data-index='0']")
same(badge.get('data-source'), cons['residual_pj'])
assert badge.get('data-zero-residual') == ('true' if cons['zero_residual'] else 'false')
assert badge.get('data-bit-conserved') == ('true' if cons['bit_conserved'] else 'false')
if 'execution' in data:
    meta = data['execution']
    edges = {ch['id']: ch for ch in data['topology']['channels']}
    levels = meta['initial_occupancies'].copy()
    assert levels.keys() == edges.keys()
    sent = undone = committed = 0
    steps = data['timeline']['steps']
    assert len(steps) == meta['forward_ticks'] * (2 if meta['restored'] else 1)
    for tick, step in enumerate(steps):
        assert step['tick'] == tick
        delta = dict.fromkeys(edges, 0)
        stalled = set()
        issued = 0
        for ev in step['region_events']:
            op, cid = ev['op'], ev['channel_id']
            issued += not op.endswith('_stall')
            if op == 'compute':
                assert cid is None
                continue
            edge = edges[cid]
            owner = 'src' if op in ('send', 'unsend', 'send_stall') else 'dst'
            assert ev['region_id'] == edge[owner]
            if op.endswith('_stall'):
                stalled.add(cid)
                full = (op == 'send_stall') == (step['direction'] == 'forward')
                assert levels[cid] == (edge['capacity'] if full else 0)
                continue
            delta[cid] += {'send':1, 'unrecv':1, 'recv':-1, 'unsend':-1, 'commit':-1}[op]
            sent += op == 'send'
            undone += op == 'unsend'
            committed += op == 'commit'
            if op == 'commit':
                assert edge['has_commit_horizon']
        assert issued == 1
        samples = step['channel_occupancies']
        assert len(samples) == len(edges) and {o['channel_id'] for o in samples} == edges.keys()
        for sample in samples:
            cid = sample['channel_id']
            levels[cid] += delta[cid]
            assert 0 <= levels[cid] == sample['occupancy'] <= edges[cid]['capacity']
            assert sample['stalled'] == (cid in stalled)
    assert (cons['forward_tokens'], cons['reverse_tokens'], cons['committed_tokens']) == (sent, undone, committed)
    assert cons['residual_words'] == sum(levels.values())
    assert cons['residual_pj'] == 0
    assert cons['zero_residual'] == (cons['bit_conserved'] and sent == undone + committed and not sum(levels.values()))
    if meta['restored']:
        assert levels == meta['initial_occupancies'] and committed == 0 and sent == undone
        assert cons['bit_conserved']
"#;
    let mut child = Command::new("python3")
        .args(["-I", "-B", "-c", script])
        .stdin(Stdio::piped())
        .spawn()
        .expect("start independent XML and JSON parsers");
    write!(
        child.stdin.take().unwrap(),
        "{html}\0{json}\0{topo}\0{timeline}\0{flame}\0{profile}"
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
}
