//! Static CSS and self-contained vanilla JS controller for `trace_page`.

pub(crate) const TRACE_CSS: &str = concat!(
    "*{box-sizing:border-box}\n",
    "body.viz{margin:0;padding:18px 16px 32px;background:var(--surface);color:var(--ink);",
    "font:13.5px/1.45 system-ui,-apple-system,\"Segoe UI\",sans-serif}\n",
    "body.viz main{max-width:960px;margin:0 auto;display:flex;flex-direction:column;gap:10px}\n",
    "body.viz h1{font-size:19px;margin:0}\n",
    "body.viz p.lead{color:var(--ink2);margin:2px 0 0;font-size:12px}\n",
    ".kpis{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:8px}\n",
    ".kpi{border:1px solid var(--grid);border-radius:8px;padding:9px 11px;background:var(--surface)}\n",
    ".kpi-v{font-size:16px;font-weight:700;font-variant-numeric:tabular-nums}\n",
    ".kpi-l{font-size:11px;color:var(--ink2);margin-top:2px}\n",
    ".controls{border:1px solid var(--grid);border-radius:8px;padding:10px 12px;display:flex;flex-direction:column;gap:8px}\n",
    ".ctrl-row{display:flex;flex-wrap:wrap;align-items:center;gap:6px}\n",
    ".btn{appearance:none;border:1px solid var(--axis);background:var(--surface);color:var(--ink);",
    "font:600 11.5px ui-monospace,SFMono-Regular,Menlo,monospace;padding:4px 9px;border-radius:6px;cursor:pointer}\n",
    ".btn:hover{border-color:var(--ink)}\n",
    ".btn.on{background:var(--s0);color:#fff;border-color:var(--s0)}\n",
    ".scrubber{width:100%;accent-color:var(--s0);cursor:pointer}\n",
    ".status-bar{border:1px solid var(--grid);border-radius:8px;padding:9px 12px;display:flex;flex-wrap:wrap;align-items:center;gap:8px}\n",
    ".pill{font:600 11px ui-monospace,SFMono-Regular,Menlo,monospace;padding:2px 7px;border-radius:4px;",
    "background:var(--q0);color:var(--ink);border:1px solid var(--grid)}\n",
    ".pill.fwd{background:var(--s0);color:#fff;border-color:var(--s0)}\n",
    ".pill.bwd{background:var(--s6);color:#fff;border-color:var(--s6)}\n",
    ".pill.warn{background:var(--flag);color:#fff;border-color:var(--flag)}\n",
    ".instr-now{font:700 13px ui-monospace,SFMono-Regular,Menlo,monospace;padding:2px 8px;border-radius:4px;",
    "background:var(--q0);border:1px solid var(--axis);color:var(--ink)}\n",
    ".grid2{display:grid;grid-template-columns:1.35fr 1fr;gap:10px;align-items:start}\n",
    ".panel{border:1px solid var(--grid);border-radius:8px;padding:10px 12px}\n",
    ".panel-hd{display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px;",
    "font-size:11px;font-weight:700;text-transform:uppercase;letter-spacing:.05em;color:var(--ink2)}\n",
    ".reg-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(136px,1fr));gap:6px}\n",
    ".reg{border:1px solid var(--grid);border-radius:6px;padding:6px 8px;background:var(--surface)}\n",
    ".reg.chg{border-color:var(--s1);box-shadow:0 0 0 1px var(--s1)}\n",
    ".reg-top{display:flex;justify-content:space-between;align-items:center;gap:4px}\n",
    ".reg-id{font:700 11.5px ui-monospace,SFMono-Regular,Menlo,monospace}\n",
    ".reg-var{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--ink2);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\n",
    ".reg-val{font:700 12.5px ui-monospace,SFMono-Regular,Menlo,monospace;margin-top:3px;font-variant-numeric:tabular-nums}\n",
    ".reg-hex{font:10px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--ink2)}\n",
    ".reg-bot{display:flex;justify-content:space-between;align-items:center;margin-top:4px;gap:4px}\n",
    ".chg-tag{font:600 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--s1)}\n",
    ".ch-badge{font:700 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;padding:1px 5px;border-radius:3px}\n",
    ".ch-zero{background:var(--q0);color:var(--ink2)}\n",
    ".ch-live{background:var(--s0);color:#fff}\n",
    ".ch-peak{background:var(--s1);color:#fff}\n",
    ".ch-nullzero{background:var(--s6);color:#fff}\n",
    ".tape{max-height:360px;overflow-y:auto;font:11.5px/1.55 ui-monospace,SFMono-Regular,Menlo,monospace}\n",
    ".tape-row{display:flex;gap:8px;padding:2px 6px;border-radius:4px;cursor:pointer}\n",
    ".tape-row:hover{background:var(--q0)}\n",
    ".tape-row.cur{background:var(--s0);color:#fff;font-weight:700}\n",
    ".tape-row.cur.bwd{background:var(--s6)}\n",
    ".tape-pc{min-width:34px;text-align:right;opacity:.75}\n",
    ".mem-table{width:100%;border-collapse:collapse;font:11.5px ui-monospace,SFMono-Regular,Menlo,monospace}\n",
    ".mem-table th,.mem-table td{text-align:left;padding:4px 7px;border-bottom:1px solid var(--grid)}\n",
    ".mem-table th{color:var(--ink2);font-size:10.5px;text-transform:uppercase}\n",
    ".mem-table tr.chg td{color:var(--s1);font-weight:700}\n",
    "details.src-box{border:1px solid var(--grid);border-radius:8px;padding:8px 12px}\n",
    "details.src-box summary{cursor:pointer;font:600 12px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--ink)}\n",
    "pre.src-pre{margin:8px 0 0;padding:8px;border-radius:6px;background:var(--q0);overflow-x:auto;",
    "font:11.5px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace}\n",
    ".store-line{font:11.5px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--ink2);word-break:break-all}\n",
    "@media(max-width:660px){.kpis{grid-template-columns:repeat(2,minmax(0,1fr))}.grid2{grid-template-columns:1fr}}\n",
);

pub(crate) const TRACE_JS: &str = r##"
(function(){
  const raw = document.getElementById('trace-data');
  if (!raw) return;
  const data = JSON.parse(raw.textContent || '{}');
  const frames = data.frames || [];
  if (!frames.length) return;

  function esc(s) {
    return String(s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }
  function hex32(v) {
    return '0x' + (v >>> 0).toString(16).padStart(8, '0');
  }
  const CH_LABEL = { zero: 'Word0', live: 'Live', peak: 'Peak', nullzero: 'NullZero' };

  const scrub = document.getElementById('scrub');
  const statusEl = document.getElementById('status-bar');
  const regsEl = document.getElementById('reg-grid');
  const chgCountEl = document.getElementById('chg-count');
  const memWrap = document.getElementById('mem-wrap');
  const tapeEl = document.getElementById('tape');
  const playBtn = document.getElementById('btn-play');

  let cur = 0;
  let timer = null;

  function buildTape() {
    if (!tapeEl) return;
    tapeEl.innerHTML = data.disasm.map((ins, pc) =>
      '<div class="tape-row" data-pc="' + pc + '">' +
        '<span class="tape-pc">' + pc + '</span>' +
        '<span>' + esc(ins) + '</span>' +
      '</div>'
    ).join('');
    tapeEl.addEventListener('click', (ev) => {
      const row = ev.target.closest('[data-pc]');
      if (!row) return;
      const targetPc = Number(row.dataset.pc);
      for (let off = 1; off <= frames.length; off++) {
        const j = (cur + off) % frames.length;
        if (frames[j].execPc === targetPc) { go(j); return; }
      }
    });
  }

  function render() {
    const f = frames[cur];
    const rawPrev = cur > 0 ? frames[cur - 1] : null;
    const prev = rawPrev && rawPrev.dir === f.dir && f.dirStep === rawPrev.dirStep + 1
      ? rawPrev
      : null;
    if (scrub) scrub.value = String(cur);

    const dirCls = f.dir === 'forward' ? 'fwd' : 'bwd';
    const dirTxt = f.dir === 'forward' ? 'FORWARD · DIR=0' : 'BACKWARD · DIR=1';
    const insTxt = f.execPc !== null && data.disasm[f.execPc] !== undefined
      ? data.disasm[f.execPc]
      : 'ENTRY BOUNDARY (PC 0)';
    const pcTxt = f.execPc !== null ? 'PC ' + f.execPc : 'PC ' + f.pc + ' (done)';
    const noteWarn = f.note && /(Trap|Assert|Truncated|Limit|Unclean|Contract)/.test(f.note);
    const noteHtml = f.note
      ? '<span class="pill' + (noteWarn ? ' warn' : '') + '">' + esc(f.note) + '</span>'
      : '';

    statusEl.innerHTML =
      '<span class="pill ' + dirCls + '">' + dirTxt + '</span>' +
      '<span class="pill">Frame ' + (cur + 1) + ' / ' + frames.length + ' (dir step ' + f.dirStep + ')</span>' +
      '<span class="pill">' + esc(pcTxt) + '</span>' +
      '<span class="pill">BR ' + Number(f.br) + '</span>' +
      '<span class="instr-now">' + esc(insTxt) + '</span>' +
      noteHtml;

    const prevMap = new Map();
    if (prev) {
      for (const r of prev.regs) prevMap.set(r[0], r);
    }
    let changed = 0;
    regsEl.innerHTML = f.regs.map(([ri, w, ch]) => {
      const pr = prevMap.get(ri);
      const isChg = pr ? (pr[1] !== w || pr[2] !== ch) : false;
      if (isChg) changed++;
      const home = data.homes[ri] || '';
      const delta = isChg && pr
        ? (pr[1] !== w ? (pr[1] >>> 0) + '→' + (w >>> 0) : CH_LABEL[pr[2]] + '→' + CH_LABEL[ch])
        : '';
      return '<div class="reg' + (isChg ? ' chg' : '') + '">' +
        '<div class="reg-top">' +
          '<span class="reg-id">r' + ri + '</span>' +
          '<span class="reg-var">' + esc(home) + '</span>' +
        '</div>' +
        '<div class="reg-val">' + (w >>> 0).toLocaleString() + '</div>' +
        '<div class="reg-hex">' + hex32(w) + '</div>' +
        '<div class="reg-bot">' +
          '<span class="ch-badge ch-' + esc(ch) + '">' + esc(CH_LABEL[ch] || ch) + '</span>' +
          (delta ? '<span class="chg-tag">' + esc(delta) + '</span>' : '') +
        '</div>' +
      '</div>';
    }).join('');
    if (chgCountEl) chgCountEl.textContent = changed ? changed + ' changed' : '0 changed';

    if (memWrap) {
      const prevMem = new Map();
      if (prev) { for (const m of prev.mem) prevMem.set(m[0], m[1]); }
      const addrs = new Set(f.mem.map(m => m[0]));
      if (prev) { for (const m of prev.mem) { if (!addrs.has(m[0])) addrs.add(m[0]); } }
      const curMem = new Map(f.mem);
      const sorted = Array.from(addrs).sort((a, b) => a - b);
      if (!sorted.length) {
        memWrap.innerHTML = '<div class="store-line">All data memory words are 0.</div>';
      } else {
        memWrap.innerHTML = '<table class="mem-table"><thead><tr><th>Addr</th><th>Dec</th><th>Hex</th><th>Diff</th></tr></thead><tbody>' +
          sorted.map(a => {
            const v = curMem.has(a) ? curMem.get(a) : 0;
            const pv = prevMem.has(a) ? prevMem.get(a) : 0;
            const diff = prev && v !== pv;
            return '<tr class="' + (diff ? 'chg' : '') + '">' +
              '<td>m[' + a + ']</td>' +
              '<td>' + (v >>> 0) + '</td>' +
              '<td>' + hex32(v) + '</td>' +
              '<td>' + (diff ? (pv >>> 0) + '→' + (v >>> 0) : '—') + '</td>' +
            '</tr>';
          }).join('') +
        '</tbody></table>';
      }
    }

    if (tapeEl) {
      for (const row of tapeEl.querySelectorAll('.tape-row.cur')) {
        row.classList.remove('cur', 'bwd');
      }
      if (f.execPc !== null) {
        const hit = tapeEl.querySelector('[data-pc="' + f.execPc + '"]');
        if (hit) {
          hit.classList.add('cur');
          if (f.dir === 'backward') hit.classList.add('bwd');
          hit.scrollIntoView({ block: 'nearest' });
        }
      }
    }
  }

  function stopPlay() {
    if (timer !== null) { clearInterval(timer); timer = null; }
    if (playBtn) { playBtn.classList.remove('on'); playBtn.textContent = 'Play'; }
  }
  function go(i) {
    cur = Math.max(0, Math.min(frames.length - 1, i));
    render();
  }

  buildTape();
  render();

  if (scrub) scrub.addEventListener('input', () => { stopPlay(); go(Number(scrub.value)); });
  document.getElementById('btn-start').addEventListener('click', () => { stopPlay(); go(0); });
  document.getElementById('btn-prev').addEventListener('click', () => { stopPlay(); go(cur - 1); });
  document.getElementById('btn-next').addEventListener('click', () => { stopPlay(); go(cur + 1); });
  document.getElementById('btn-end').addEventListener('click', () => { stopPlay(); go(frames.length - 1); });
  document.getElementById('btn-turn').addEventListener('click', () => { stopPlay(); go(data.turnaround || 0); });
  if (playBtn) {
    playBtn.addEventListener('click', () => {
      if (timer !== null) { stopPlay(); return; }
      if (cur >= frames.length - 1) go(0);
      playBtn.classList.add('on');
      playBtn.textContent = 'Pause';
      timer = setInterval(() => {
        if (cur >= frames.length - 1) { stopPlay(); return; }
        go(cur + 1);
      }, 240);
    });
  }
  document.addEventListener('keydown', (ev) => {
    if (ev.target && (ev.target.tagName === 'INPUT' || ev.target.tagName === 'TEXTAREA')) return;
    if (ev.key === 'ArrowLeft') { ev.preventDefault(); stopPlay(); go(cur - 1); }
    else if (ev.key === 'ArrowRight') { ev.preventDefault(); stopPlay(); go(cur + 1); }
    else if (ev.key === 'Home') { ev.preventDefault(); stopPlay(); go(0); }
    else if (ev.key === 'End') { ev.preventDefault(); stopPlay(); go(frames.length - 1); }
    else if (ev.key === ' ') { ev.preventDefault(); if (playBtn) playBtn.click(); }
  });
})();
"##;
