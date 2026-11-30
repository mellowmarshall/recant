//! Static page CSS and inline vanilla JS controller for `arch_page`.

pub(crate) const PAGE_CSS: &str = concat!(
    "*{box-sizing:border-box}\n",
    "body.viz{margin:0;padding:20px 16px 36px;background:var(--surface);color:var(--ink);",
    "font:13.5px/1.45 system-ui,-apple-system,\"Segoe UI\",sans-serif}\n",
    "body.viz main{max-width:960px;margin:0 auto;display:flex;flex-direction:column;gap:12px}\n",
    "body.viz h1{font-size:20px;margin:0}\n",
    "body.viz h2{font-size:15px;margin:16px 0 4px}\n",
    "body.viz p.lead{color:var(--ink2);margin:2px 0 0;font-size:12.5px}\n",
    ".kpis{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:8px}\n",
    ".kpi{border:1px solid var(--grid);border-radius:8px;padding:10px 12px;background:var(--surface)}\n",
    ".kpi-v{font-size:18px;font-weight:700;font-variant-numeric:tabular-nums}\n",
    ".kpi-l{font-size:11px;color:var(--ink2);margin-top:2px}\n",
    ".toolbar{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:8px;",
    "border:1px solid var(--grid);border-radius:8px;padding:8px 10px}\n",
    ".grp{display:flex;flex-wrap:wrap;gap:5px;align-items:center}\n",
    ".btn{appearance:none;border:1px solid var(--axis);background:var(--surface);color:var(--ink);",
    "font:500 11.5px system-ui,sans-serif;padding:4px 9px;border-radius:999px;cursor:pointer;",
    "display:inline-flex;align-items:center;gap:5px}\n",
    ".btn:hover{border-color:var(--ink)}\n",
    ".btn.on{background:var(--s0);color:#fff;border-color:var(--s0)}\n",
    ".dot{width:7px;height:7px;border-radius:50%;display:inline-block}\n",
    ".search{border:1px solid var(--axis);background:var(--surface);color:var(--ink);",
    "border-radius:6px;padding:4px 8px;font:12px ui-monospace,SFMono-Regular,Menlo,monospace;min-width:170px}\n",
    ".panel{border:1px solid var(--grid);border-radius:8px;padding:10px 12px;overflow-x:auto}\n",
    ".hint{display:flex;flex-wrap:wrap;justify-content:space-between;gap:8px;font-size:11px;color:var(--ink2);margin-bottom:8px}\n",
    ".leg{display:flex;flex-wrap:wrap;gap:10px;align-items:center}\n",
    ".sw{display:inline-block;width:12px;height:3px;border-radius:2px;margin-right:4px;vertical-align:middle}\n",
    ".sw.dash{border-top:2px dashed var(--flag);height:0;background:none}\n",
    "svg.dag-svg{display:block;width:100%;height:auto}\n",
    ".inspector{border:1px solid var(--grid);border-radius:8px;padding:12px 14px;display:grid;",
    "grid-template-columns:1.35fr 1fr;gap:12px}\n",
    ".ins-head{display:flex;flex-wrap:wrap;align-items:center;gap:7px}\n",
    ".ins-name{font:700 14px ui-monospace,SFMono-Regular,Menlo,monospace}\n",
    ".pill{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;padding:2px 6px;border-radius:4px;",
    "background:var(--q0);color:var(--ink2);border:1px solid var(--grid)}\n",
    ".ins-desc{margin:6px 0;font-size:12px;color:var(--ink2)}\n",
    ".ins-lbl{font-size:10px;font-weight:700;text-transform:uppercase;letter-spacing:.05em;color:var(--ink2);margin:6px 0 4px}\n",
    ".chips{display:flex;flex-wrap:wrap;gap:4px}\n",
    ".jchip{appearance:none;border:1px solid var(--axis);background:var(--q0);color:var(--ink);",
    "font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;padding:2px 7px;border-radius:4px;cursor:pointer;text-decoration:none}\n",
    ".jchip.up{border-color:var(--s0)}\n",
    ".jchip.down{border-color:var(--s1)}\n",
    "details.crate-sec{border:1px solid var(--grid);border-radius:8px;padding:8px 12px}\n",
    "details.crate-sec[open]{padding-bottom:12px}\n",
    "details.crate-sec summary{cursor:pointer;display:flex;flex-wrap:wrap;align-items:center;gap:8px;",
    "font:600 13px ui-monospace,SFMono-Regular,Menlo,monospace;list-style:none}\n",
    "details.crate-sec summary::-webkit-details-marker{display:none}\n",
    ".crate-meta{font:11px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--ink2);margin-left:auto}\n",
    ".mod-table{width:100%;border-collapse:collapse;margin-top:10px;font-size:11.5px}\n",
    ".mod-table th,.mod-table td{text-align:left;padding:4px 8px;border-bottom:1px solid var(--grid);vertical-align:top}\n",
    ".mod-table th{color:var(--ink2);font-size:10.5px;text-transform:uppercase;letter-spacing:.04em}\n",
    ".mono{font-family:ui-monospace,SFMono-Regular,Menlo,monospace}\n",
    ".hidden{display:none!important}\n",
    "@media(max-width:640px){.kpis{grid-template-columns:repeat(2,minmax(0,1fr))}.inspector{grid-template-columns:1fr}}\n",
);

pub(crate) const INTERACT_JS: &str = r##"
(function(){
  const svgs = Array.from(document.querySelectorAll('svg.dag-svg'));
  function esc(s) {
    return String(s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }
  function wireDag(svg, onSelect) {
    const nodes = Array.from(svg.querySelectorAll('.dag-node'));
    const edges = Array.from(svg.querySelectorAll('.dag-edge, .dag-arr'));
    let locked = null;
    let hovered = null;
    let band = 'all';
    let query = '';
    function edgesActive() {
      const showAll = svg.classList.contains('show-all');
      return Array.from(svg.querySelectorAll('.dag-edge')).filter(e =>
        showAll || e.dataset.reduced === 'true' || e.dataset.kind === 'back'
      );
    }
    function coneOf(id) {
      const es = edgesActive();
      const up = new Set(), down = new Set();
      let q = [id];
      while (q.length) {
        const cur = q.shift();
        for (const e of es) {
          if (e.dataset.to === cur && !up.has(e.dataset.from)) { up.add(e.dataset.from); q.push(e.dataset.from); }
        }
      }
      q = [id];
      while (q.length) {
        const cur = q.shift();
        for (const e of es) {
          if (e.dataset.from === cur && !down.has(e.dataset.to)) { down.add(e.dataset.to); q.push(e.dataset.to); }
        }
      }
      return { up, down };
    }
    function paint() {
      const focus = hovered || locked;
      const cone = focus ? coneOf(focus) : null;
      const q = query.trim().toLowerCase();
      for (const n of nodes) {
        const id = n.dataset.id;
        const okBand = band === 'all' || n.dataset.band === band;
        const hay = (n.dataset.search || id).toLowerCase();
        const okQ = !q || hay.includes(q);
        n.classList.remove('dim', 'sel', 'up', 'down');
        if (!okBand || !okQ) { n.classList.add('dim'); continue; }
        if (focus) {
          if (id === focus) n.classList.add('sel');
          else if (cone.up.has(id)) n.classList.add('up');
          else if (cone.down.has(id)) n.classList.add('down');
          else n.classList.add('dim');
        }
      }
      for (const e of edges) {
        e.classList.remove('dim', 'up', 'down');
        if (!focus) continue;
        const f = e.dataset.from, t = e.dataset.to;
        const isUp = (t === focus || cone.up.has(t)) && cone.up.has(f);
        const isDown = (f === focus || cone.down.has(f)) && cone.down.has(t);
        if (isUp) e.classList.add('up');
        else if (isDown) e.classList.add('down');
        else e.classList.add('dim');
      }
      if (onSelect && focus) onSelect(focus, cone);
    }
    for (const n of nodes) {
      n.addEventListener('pointerenter', () => { hovered = n.dataset.id; paint(); });
      n.addEventListener('pointerleave', () => { hovered = null; paint(); });
      n.addEventListener('click', () => {
        locked = locked === n.dataset.id ? null : n.dataset.id;
        paint();
      });
    }
    return {
      setBand(b) { band = b; paint(); },
      setQuery(v) { query = v; paint(); },
      lock(id) { locked = id; paint(); },
      repaint: paint,
    };
  }

  const metaEl = document.getElementById('arch-meta');
  const meta = metaEl ? JSON.parse(metaEl.textContent || '{}') : {};
  const ins = document.getElementById('inspector');
  const wsSvg = document.querySelector('svg[data-view="arch-workspace"]');
  let wsCtrl = null;

  function renderInspector(id, cone) {
    if (!ins || !meta[id]) return;
    const c = meta[id];
    const up = c.deps.map(d => '<button class="jchip up" data-jump="' + esc(d) + '">' + esc(d.replace(/^recant-/, '')) + '</button>').join('')
      || '<span class="pill">none (root)</span>';
    const down = c.users.map(d => '<button class="jchip down" data-jump="' + esc(d) + '">' + esc(d.replace(/^recant-/, '')) + '</button>').join('')
      || '<span class="pill">none (top)</span>';
    const jumpSub = c.hasSub ? '<a class="jchip" href="#crate-' + esc(id) + '" data-open="' + esc(id) + '">Open module sub-DAG ↓</a>' : '';
    ins.innerHTML =
      '<div>' +
        '<div class="ins-head">' +
          '<span class="dot" style="background:var(--s' + Number(c.slot) + ')"></span>' +
          '<span class="ins-name">' + esc(id) + '</span>' +
          '<span class="pill">L' + Number(c.level) + '</span>' +
          '<span class="pill">' + Number(c.files) + ' files · ' + Number(c.loc).toLocaleString() + ' LOC · ' + esc(c.share) + '% of workspace</span>' +
          jumpSub +
        '</div>' +
        '<div class="ins-desc">' + esc(c.desc) + '</div>' +
        '<div class="ins-lbl">Modules (' + Number(c.rawMods) + (c.clustered ? ' clustered into ' + Number(c.shownMods) : '') + ')</div>' +
        '<div class="chips">' + c.modNames.slice(0, 14).map(m => '<span class="pill">' + esc(m) + '</span>').join('') + '</div>' +
      '</div>' +
      '<div>' +
        '<div class="ins-lbl">Direct prerequisites (' + c.deps.length + (cone ? ' · ' + cone.up.size + ' upstream' : '') + ')</div>' +
        '<div class="chips">' + up + '</div>' +
        '<div class="ins-lbl">Direct dependents (' + c.users.length + (cone ? ' · ' + cone.down.size + ' downstream' : '') + ')</div>' +
        '<div class="chips">' + down + '</div>' +
      '</div>';
    for (const b of ins.querySelectorAll('[data-jump]')) {
      b.addEventListener('click', () => { if (wsCtrl) wsCtrl.lock(b.dataset.jump); });
    }
    for (const a of ins.querySelectorAll('[data-open]')) {
      a.addEventListener('click', () => {
        const d = document.getElementById('crate-' + a.dataset.open);
        if (d) d.open = true;
      });
    }
  }

  for (const s of svgs) {
    if (s === wsSvg) {
      for (const n of s.querySelectorAll('.dag-node')) {
        const c = meta[n.dataset.id];
        if (c) n.dataset.search = [n.dataset.id, c.desc].concat(c.modNames).join(' ');
      }
      wsCtrl = wireDag(s, renderInspector);
      const first = Object.keys(meta).includes('recant-cli') ? 'recant-cli' : Object.keys(meta)[0];
      if (first) renderInspector(first, null);
    } else {
      wireDag(s, null);
    }
  }

  const bandBar = document.getElementById('band-bar');
  if (bandBar && wsCtrl) {
    bandBar.addEventListener('click', (ev) => {
      const btn = ev.target.closest('[data-band]');
      if (!btn) return;
      for (const b of bandBar.querySelectorAll('[data-band]')) b.classList.toggle('on', b === btn);
      wsCtrl.setBand(btn.dataset.band);
    });
  }
  const search = document.getElementById('arch-search');
  if (search) {
    search.addEventListener('input', () => {
      const q = search.value.trim().toLowerCase();
      if (wsCtrl) wsCtrl.setQuery(q);
      for (const sec of document.querySelectorAll('details.crate-sec')) {
        const hay = (sec.dataset.search || '').toLowerCase();
        sec.classList.toggle('hidden', Boolean(q) && !hay.includes(q));
      }
    });
  }
  const redBtn = document.getElementById('toggle-red');
  if (redBtn) {
    redBtn.addEventListener('click', () => {
      const showAll = !redBtn.classList.contains('all');
      redBtn.classList.toggle('all', showAll);
      redBtn.classList.toggle('on', !showAll);
      redBtn.textContent = showAll ? 'All direct edges' : 'Transitive reduction';
      for (const s of svgs) s.classList.toggle('show-all', showAll);
      if (wsCtrl) wsCtrl.repaint();
    });
  }
  const expBtn = document.getElementById('toggle-expand');
  if (expBtn) {
    expBtn.addEventListener('click', () => {
      const secs = Array.from(document.querySelectorAll('details.crate-sec'));
      const anyClosed = secs.some(d => !d.open);
      for (const d of secs) d.open = anyClosed;
      expBtn.textContent = anyClosed ? 'Collapse all crates' : 'Expand all crates';
    });
  }
})();
"##;
