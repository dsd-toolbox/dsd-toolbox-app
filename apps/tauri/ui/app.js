// DSD Toolbox. GPL-3.0-or-later. The engines are the core's; this file only shows them.
const shell = window.shell;
const $ = (s, r = document) => r.querySelector(s);
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const base = p => p.split(/[\\/]/).pop();
const fmtSize = n => n > 1e6 ? (n / 1e6).toFixed(1) + ' MB' : Math.round(n / 1e3) + ' kB';

const ICONS = {
  Measure: '<path d="M3 17l5-5 4 4 8-9"/><path d="M3 21h18"/>',
  Convert: '<path d="M4 8h13l-3-3M20 16H7l3 3"/>',
  Upsample: '<path d="M4 20V10M10 20V4M16 20v-7M22 20V8"/>',
  'Copy a disc': '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/>',
  Results: '<path d="M5 4h14v16H5zM9 9h6M9 13h6M9 17h3"/>',
};
const PAGES = ['Copy a disc', 'Convert', 'Upsample', 'Measure'];
// Results sits alone at the bottom of the sidebar, so it does not compete with the main functions.
const BOTTOM = ['Results'];
const CONVERT_PRESETS = [];
for (const [fmt, label] of [['wav', 'WAV'], ['flac', 'FLAC'], ['aiff', 'AIFF'], ['alac', 'ALAC (m4a)']])
  for (const [hz, khz] of [[88200, '88.2'], [176400, '176.4'], [352800, '352.8']])
    for (const bits of fmt === 'alac' ? [16] : [24, 16]) {
      const ok = true;
      CONVERT_PRESETS.push([`${label} ${bits}-bit / ${khz} kHz`, ok, ok ? '' : 'FLAC output is limited to 88.2 kHz', { rate_hz: hz, format: fmt, bits }]);
    }
const UPSAMPLE_PRESETS = [['DSD64 (PCM input only)', true, '', 64], ['DSD128', true, '', 128], ['DSD256', true, '', 256], ['DSD512', true, '', 512], ['DSD1024 (about 2.7 GB per 4-minute stereo track)', true, '', 1024]];
// "~/Music/DSD Toolbox", shortened from the left when long; the full path is the tooltip.
let HOME = '';
function shortPath(p) {
  if (!p) return 'Not chosen (default used)';
  let t = HOME && p.startsWith(HOME) ? '~' + p.slice(HOME.length) : p;
  if (t.length > 44) t = '…' + t.slice(-43);
  return t;
}
const saveTo = canOpen => `<span class="saveto">Save to: <span class="path" title="${esc(st.outDir)}">${esc(shortPath(st.outDir))}</span><button class="btn small" id="outbtn">Change…</button>${canOpen ? '<button class="linkbtn" id="openout">Open</button>' : ''}</span>`;
const LATER = 'Coming in a later beta';

const st = {
  page: 'Convert', outDir: '', results: [], jobs: {},
  convert: { files: [], preset: CONVERT_PRESETS[0][0] },
  upsample: { files: [], preset: 'DSD128' },
  measure: { status: null, file: '', spectrum: true, jobId: null },
  disc: { tab: 'iso', iso: '', info: null, area: 'stereo', host: '', port: 2002, ps3info: null, connecting: false, lookup: true, fmt: 'dsf', jobId: null, err: '', lk: null, checking: false },
};

function toast(msg) { const t = $('#toast'); t.textContent = msg; t.classList.add('show'); setTimeout(() => t.classList.remove('show'), 3500); }
const openFolderAction = window.openFolderUi.createOpenFolderHandler({
  showFolder: path => shell.showFolder(path),
  copyText: text => shell.copyText(text),
  ui: {
    banner: $('#open-err'),
    message: $('#open-err-msg'),
    path: $('#open-err-path'),
    copyBtn: $('#open-err-copy'),
    dismissBtn: $('#open-err-dismiss'),
  },
  notify: toast,
});
const openFolder = path => openFolderAction.open(path);

// ---- navigation
function buildNav() {
  $('#nav').innerHTML = PAGES.map((p, i) => `<li><button data-p="${p}" aria-keyshortcuts="Alt+${i + 1}"><svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[p]}</svg>${p}</button></li>`).join('');
  $('#navb').innerHTML = BOTTOM.map(p => `<li><button data-p="${p}"><svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[p]}</svg>${p}<span class="badge" id="badge" hidden></span></button></li>`).join('');
  for (const id of ['#nav', '#navb']) $(id).addEventListener('click', e => { const b = e.target.closest('button'); if (b) go(b.dataset.p); });
}
function updateBadge() {
  const b = $('#badge'); if (!b) return;
  b.hidden = !st.unseen; b.textContent = st.unseen;
  b.setAttribute('aria-label', `${st.unseen} new`);
}
function go(p) {
  st.page = p;
  if (p === 'Results') st.unseen = 0;
  updateBadge();
  document.querySelectorAll('#nav button, #navb button').forEach(b => b.dataset.p === p ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current'));
  render();
}
// Add files and Choose output folder are also in the File menu (macOS); elsewhere these shortcuts are all there is.
async function addFilesHere() {
  if (st.page === 'Copy a disc') { const s = await shell.openIso(); if (s) await loadIso(s); return; }
  if (st.page !== 'Upsample') go('Convert');
  await pickFiles(activeList());
}
document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'o' && !e.altKey) { e.shiftKey ? pickOut() : addFilesHere(); e.preventDefault(); return; }
  if (e.altKey && e.key >= '1' && e.key <= String(PAGES.length)) { go(PAGES[+e.key - 1]); e.preventDefault(); }
});

// ---- dialogs
const EXTS = { Convert: ['dsf', 'dff'], Upsample: ['dsf', 'dff', 'wav', 'flac', 'aif', 'aiff', 'm4a', 'mp3', 'aac', 'ogg'] };
async function pickFiles(q) {
  const sel = await shell.openFiles(q === st.upsample ? EXTS.Upsample : EXTS.Convert);
  if (sel.length) await addFiles(q, sel);
}
async function pickOut() {
  const d = await shell.openFolder(st.outDir);
  if (d) { st.outDir = d; render(); }
}
async function addFiles(q, paths) {
  const exts = q === st.upsample ? EXTS.Upsample : EXTS.Convert;
  const re = new RegExp('\\.(' + exts.join('|') + ')$', 'i');
  for (const p of paths) {
    if (!re.test(p) || q.files.some(f => f.path === p)) continue;
    q.files.push({ path: p, name: base(p), size: await shell.fileSize(p), jobId: null });
  }
  render();
}
function activeList() { return st.page === 'Upsample' ? st.upsample : st.convert; }

// ---- queue (the engine is the core's; this only shows it)
const jobOf = f => f.jobId && st.jobs[f.jobId];
const fstate = f => (jobOf(f) ? jobOf(f).state : 'queued');
const fpct = f => (jobOf(f) ? jobOf(f).pct : 0);
const busy = q => q.files.some(f => ['queued', 'running'].includes(fstate(f)) && f.jobId);
const presetVal = (list, name) => (list.find(p => p[0] === name) || list[0])[3];

// Files that are already there are never overwritten unless the user says so.
function askExisting(c) {
  return new Promise(resolve => {
    const dlg = $('#exists');
    const one = c.total === 1;
    $('#exists-msg').textContent = `${c.existing} of ${c.total} ${one ? 'file' : 'files'} already ${c.existing === 1 ? 'exists' : 'exist'} in ${c.folder}.`;
    dlg.returnValue = '';
    dlg.onclose = () => resolve(dlg.returnValue || null);
    dlg.showModal();
  });
}
// Returns the choice for the specs ('skip', 'replace', 'keep_both'), or null when the user cancels.
async function chooseExisting(specs) {
  let chk;
  try { chk = await shell.checkExisting(specs); } catch (e) { toast(String(e)); return null; }
  if (!chk.existing) return 'skip';
  return askExisting(chk);
}
const summaryText = s => `${s.written} written, ${s.skipped} skipped (already there), ${s.replaced} replaced, ${s.failed} failed`;
const resOf = f => f.jobId && st.results.find(r => r.id === f.jobId);

async function startQueue(q, kind) {
  const presets = kind === 'Convert' ? CONVERT_PRESETS : UPSAMPLE_PRESETS;
  const v = presetVal(presets, q.preset);
  const fresh = q.files.filter(f => !f.jobId);
  const specs = fresh.map(f => kind === 'Convert'
    ? { kind: 'convert', input: f.path, out_dir: st.outDir, ...v }
    : { kind: 'upsample', input: f.path, out_dir: st.outDir, mult: v, container: 'dsf' });
  q.checking = true; render();
  const choice = await chooseExisting(specs);
  q.checking = false;
  if (!choice) { render(); return; }
  for (let i = 0; i < fresh.length; i++) fresh[i].jobId = await shell.submit({ ...specs[i], existing: choice });
  render();
}
async function cancelQueue(q) {
  for (const f of q.files) if (f.jobId && ['queued', 'running'].includes(fstate(f))) await shell.cancel(f.jobId);
}
function updateRows(q) {
  q.files.forEach((f, i) => {
    const r = document.getElementById('row' + i); if (!r) return;
    const p = $('progress', r); p.value = fpct(f); p.setAttribute('aria-label', `Progress ${Math.round(fpct(f))}%`);
    const s = $('.state', r); s.textContent = stateText(f); s.className = 'state ' + fstate(f);
    r.title = jobOf(f) && jobOf(f).message || '';
  });
}
const stateText = f => {
  if (fstate(f) === 'running') return Math.round(fpct(f)) + '%';
  const r = resOf(f), s = r && r.data;
  if (fstate(f) === 'done' && s && s.skipped && !s.written && !s.replaced) return 'Skipped';
  return fstate(f)[0].toUpperCase() + fstate(f).slice(1);
};

function queueCard(q, kind, presets) {
  const rows = q.files.map((f, i) => `<li class="q" id="row${i}" title="${esc((jobOf(f) && jobOf(f).message) || '')}"><span class="name" title="${esc(f.path)}">${esc(f.name)}</span><span class="muted">${fmtSize(f.size)}</span><span class="muted">${esc(q.preset)}</span><progress max="100" value="${fpct(f)}" aria-label="Progress ${Math.round(fpct(f))}%"></progress><span class="state ${fstate(f)}">${stateText(f)}</span></li>`).join('');
  const has = s => q.files.some(f => f.jobId && fstate(f) === s);
  const fresh = q.files.some(f => !f.jobId);
  const note = kind === 'Convert' ? 'Output: WAV, AIFF, FLAC or ALAC (16-bit only), 16 or 24 bit (16-bit is dithered). Input must be DSD64.' : 'DSD input goes to DSD128 and up; DSD64 output needs a PCM input (WAV, FLAC, AIFF, ALAC, MP3, AAC or Ogg Vorbis).';
  const rs = q.files.map(resOf).filter(Boolean);
  const sum = rs.reduce((a, r) => { const x = r.data; if (x && x.written !== undefined) { a.written += x.written; a.skipped += x.skipped; a.replaced += x.replaced; a.failed += x.failed; } else if (r.outcome === 'failed') a.failed++; return a; }, { written: 0, skipped: 0, replaced: 0, failed: 0 });
  const summary = rs.length && !busy(q) ? `<div class="row progline"><span class="summary" role="status">${esc(summaryText(sum))}</span><button class="btn small" id="openq">Open folder</button></div>` : '';
  const types = kind === 'Convert' ? 'DSF or DFF' : 'DSF, DFF, WAV, FLAC, AIFF, M4A, MP3, AAC or OGG';
  const empty = `<div class="cta"><button class="btn primary big" id="add">Add files…</button><p class="muted">or drop ${types} files here</p></div>`;
  return `
  <div class="card row top">
    <label class="f">Preset<select id="preset" aria-label="Preset">${presets.map(([n, en, tip]) => `<option ${en ? '' : 'disabled'} ${n === q.preset ? 'selected' : ''} ${tip ? `title="${esc(tip)}"` : ''}>${esc(n)}</option>`).join('')}</select></label>
    <span class="spacer"></span>
    ${q.files.length ? '<button class="btn" id="add">Add more…</button>' : ''}
  </div>
  <div class="card grow">
    <div class="list ${q.files.length ? '' : 'drop'}" id="drop" aria-label="Files to ${kind === 'Convert' ? 'convert' : 'upsample'}; drop files here">${q.files.length ? `<ul class="queue" aria-label="Queue">${rows}</ul>` : empty}</div>
    <p class="muted" style="margin:8px 0 0">${note}</p>
  </div>
  <div class="actions">
    <div class="row">
      <button class="btn primary" id="start" ${fresh && !q.checking ? '' : 'disabled'}>${q.checking ? 'Checking…' : 'Start'}</button>
      <button class="btn" id="cancel" ${busy(q) ? '' : 'disabled'}>Cancel</button>
      <button class="btn" id="retry" ${has('failed') || has('cancelled') ? '' : 'disabled'}>Retry</button>
      <button class="btn" id="clear" ${has('done') ? '' : 'disabled'}>Remove completed</button>
      <span class="spacer"></span>${saveTo(rs.length > 0)}
    </div>
    ${summary}
  </div>`;
}
function wireQueue(q, kind) {
  $('#preset').onchange = e => { q.preset = e.target.value; render(); };
  $('#add').onclick = () => pickFiles(q);
  $('#outbtn').onclick = pickOut;
  if ($('#openout')) $('#openout').onclick = () => openFolder(st.outDir);
  $('#start').onclick = () => startQueue(q, kind);
  if ($('#openq')) $('#openq').onclick = () => { const r = q.files.map(resOf).filter(Boolean).pop(); openFolder(r ? r.out_dir : st.outDir); };
  $('#cancel').onclick = () => cancelQueue(q);
  $('#retry').onclick = async () => {
    for (const f of q.files) if (f.jobId && ['failed', 'cancelled'].includes(fstate(f))) { const n = await shell.retry(f.jobId); if (n) f.jobId = n; }
    render();
  };
  $('#clear').onclick = async () => {
    for (const f of q.files) if (f.jobId && fstate(f) === 'done') await shell.removeJob(f.jobId);
    q.files = q.files.filter(f => !(f.jobId && fstate(f) === 'done')); render();
  };
}
function onJob(j) {
  st.jobs[j.id] = j;
  for (const q of [st.convert, st.upsample]) {
    if (!q.files.some(f => f.jobId === j.id)) continue;
    if (j.state === 'failed') toast(`${j.name}: ${j.message}`);
    if (j.state === 'done' && !busy(q)) shell.notify('DSD Toolbox', `${q === st.convert ? 'Conversion' : 'Upsampling'} queue finished`).catch(() => {});
  }
  if (st.page === 'Convert' || st.page === 'Upsample') {
    const q = activeList(); updateRows(q);
    const prev = q._busy; q._busy = busy(q);
    if (prev !== q._busy || j.state !== 'running') render();
  } else if (st.page === 'Copy a disc' && st.disc.jobId === j.id) render();
  else if (st.page === 'Measure' && st.measure.jobId === j.id) render();
}

// ---- pages
function spectrumSvg(sp) {
  const W = 640, H = 200, f = sp.f, lo = Math.log10(f[0]), hi = Math.log10(f[f.length - 1]);
  const all = sp.db.flat(), top = Math.ceil(Math.max(...all) / 10) * 10, bot = Math.max(top - 120, Math.floor(Math.min(...all) / 10) * 10);
  const x = v => (Math.log10(v) - lo) / (hi - lo) * W, y = v => (top - Math.max(v, bot)) / (top - bot) * H;
  const lines = sp.db.map((ch, i) => `<polyline fill="none" stroke="${i ? '#e08a2c' : 'var(--accent)'}" stroke-width="1.4" points="${ch.map((v, k) => x(f[k]).toFixed(1) + ',' + y(v).toFixed(1)).join(' ')}"/>`).join('');
  return `<svg viewBox="0 0 ${W} ${H + 20}" role="img" aria-label="Spectrum, ${bot} to ${top} dB, ${f[0].toFixed(0)} Hz to ${(f[f.length - 1] / 1000).toFixed(0)} kHz" style="width:100%;max-width:${W}px;margin-top:12px"><rect width="${W}" height="${H}" fill="none" stroke="currentColor" opacity=".25"/>${lines}<text x="2" y="${H + 14}" font-size="11" fill="currentColor">${f[0].toFixed(0)} Hz</text><text x="${W - 2}" y="${H + 14}" font-size="11" text-anchor="end" fill="currentColor">${(f[f.length - 1] / 1000).toFixed(0)} kHz (log)</text><text x="4" y="12" font-size="11" fill="currentColor">${top} dB</text><text x="4" y="${H - 4}" font-size="11" fill="currentColor">${bot} dB</text></svg>`;
}
const pickArea = i => { st.disc.area = i.areas.some(a => a.area === 'stereo') ? 'stereo' : (i.areas[0] || {}).area; };
// The lookup of a loaded disc runs in the background; its result is cached by the core and the copy reuses it.
const discKey = d => (d.tab === 'iso' ? (d.iso ? 'iso:' + d.iso : '') : (d.host ? `ps3:${d.host}:${d.port}` : ''));
async function startLookup(d) {
  const k = discKey(d);
  if (!k || !d.lookup) { d.lk = null; return; }
  d.lk = { key: k, status: 'running' };
  if (d.tab === 'iso') await shell.lookupIso(d.iso); else await shell.lookupPs3(d.host, d.port);
}
async function loadIso(path) {
  const d = st.disc;
  d.tab = 'iso'; d.iso = path; d.info = null; d.err = ''; d.lk = null; d.jobId = null;
  go('Copy a disc');
  try { d.info = await shell.probeIso(path); pickArea(d.info); await startLookup(d); } catch (e) { d.err = String(e); }
  render();
}
const kindName = { analyse: 'Measure', convert: 'Convert', upsample: 'Upsample', disc_iso: 'Copy a disc', disc_ps3: 'Copy a disc (PS3)', measure: 'Measure' };
const fmtDur = ms => (ms / 1000).toFixed(1) + ' s';
const fmtSecs = s => Math.floor(s / 60) + ':' + String(Math.round(s % 60)).padStart(2, '0');

const pages = {
  Convert() {
    const q = st.convert;
    return [`<h1>Convert</h1><p class="sub">Turn DSF and DFF files into PCM.</p>` + queueCard(q, 'Convert', CONVERT_PRESETS), () => wireQueue(q, 'Convert')];
  },
  Upsample() {
    const q = st.upsample;
    return [`<h1>Upsample</h1><p class="sub">Raise DSD files to a higher DSD rate.</p>` + queueCard(q, 'Upsample', UPSAMPLE_PRESETS), () => wireQueue(q, 'Upsample')];
  },
  Measure() {
    const m = st.measure;
    const job = m.jobId && st.jobs[m.jobId];
    const res = m.jobId && st.results.find(r => r.id === m.jobId);
    const running = job && ['queued', 'running'].includes(job.state);
    const d = res && res.outcome === 'done' && res.data;
    const db = v => (v === null || v === undefined ? 'n/a' : Number(v).toFixed(2));
    const per = a => (a || []).map(db).join(' / ');
    let out = '';
    if (job && running) out = `<div class="card"><progress max="100" value="${job.pct}" aria-label="Analysis progress"></progress> <span class="state running">${Math.round(job.pct)}%</span><p class="muted" style="margin:6px 0 0">${esc(job.message)}</p></div>`;
    else if (job && job.state === 'failed') out = `<div class="card"><p style="color:var(--bad,#c33)">${esc(job.message)}</p></div>`;
    else if (job && job.state === 'cancelled') out = '<div class="card"><p class="muted">Cancelled.</p></div>';
    else if (d) out = `<div class="card"><h2 style="margin-top:0;font-size:16px">${esc(d.name || res.name)}</h2>
      <dl class="kv"><dt>Format</dt><dd>${esc(d.file.format)}, ${(d.file.rate / 1e6).toFixed(4)} MHz, ${d.file.channels} ch, ${d.file.seconds} s</dd>
      <dt>Peak</dt><dd>${db(d.level_overall.peak_dbfs)} dBFS (${db(d.level_overall.peak_db_sacd)} dB SACD)</dd>
      <dt>RMS</dt><dd>${db(d.level_overall.rms_dbfs)} dBFS (${db(d.level_overall.rms_db_sacd)} dB SACD)</dd>
      <dt>Crest factor</dt><dd>${per((d.levels || []).map(l => l.crest_db))} dB (per channel)</dd>
      <dt>Dynamic range</dt><dd>${d.dr ? esc(typeof d.dr.dr === 'number' ? 'DR' + d.dr.dr : JSON.stringify(d.dr.dr)) : esc((d.not_run && d.not_run.dr) || 'n/a')}</dd>
      <dt>Bitstream power</dt><dd>${(d.bands || []).map(b => `${esc(b.band)}: ${per(b.db)} dB`).join('<br>')}</dd>
      <dt>SHA-256</dt><dd><code style="word-break:break-all">${esc(d.sha256)}</code></dd></dl>
      ${d.spectrum ? spectrumSvg(d.spectrum) : ''}
      <p class="muted" style="margin:8px 0 0">Saved as ${esc(res.output)}</p></div>`;
    return [`<h1>Measure</h1><p class="sub">Check what a converter does to your files.</p>
    <div class="card row"><span class="path" style="max-width:60ch" title="${esc(m.file)}">${esc(m.file || 'No file chosen')}</span><button class="btn" id="mfile">Choose a DSF or DFF file…</button>
      <label class="row" style="gap:6px"><input type="checkbox" id="mspec" ${m.spectrum ? 'checked' : ''}> Include the spectrum</label>
      <span class="spacer"></span>${running ? '<button class="btn" id="mstop">Cancel</button>' : ''}<button class="btn primary" id="mrun" ${m.file && !running ? '' : 'disabled'}>Analyse</button></div>
    ${out}
    <div class="card"><div class="empty">Measuring a converter (tone, noise, linearity, null test) is coming in a later beta.</div></div>`,
    () => {
      $('#mfile').onclick = async () => { const sel = await shell.openFiles(['dsf', 'dff']); if (sel.length) { m.file = sel[0]; m.jobId = null; render(); } };
      $('#mspec').onchange = e => { m.spectrum = e.target.checked; };
      if ($('#mstop')) $('#mstop').onclick = () => shell.cancel(m.jobId);
      $('#mrun').onclick = async () => { m.jobId = await shell.submit({ kind: 'analyse', input: m.file, out_dir: st.outDir, spectrum: m.spectrum }); render(); };
    }];
  },
  'Copy a disc'() {
    const d = st.disc;
    const job = d.jobId && st.jobs[d.jobId];
    const info = d.tab === 'iso' ? d.info : d.ps3info;
    const areas = info ? info.areas : [];
    const cur = areas.find(a => a.area === d.area) || areas[0];
    const both = d.area === 'both' && areas.length > 1;
    const shown = both ? areas : cur ? [cur] : [];
    const areaName = a => (a.area === 'stereo' ? 'Stereo' : 'Multichannel');
    const lk = d.lookup && d.lk && d.lk.key === discKey(d) ? d.lk : null;
    const matched = lk && lk.status === 'matched';
    const title = matched ? lk.title : info && info.title;
    const artistRaw = matched ? lk.artist : info && info.artist;
    const artist = artistRaw && artistRaw !== title ? artistRaw : '';
    const secs = a => a.tracks.reduce((n, t) => n + t.seconds, 0);
    let status = '';
    if (lk) {
      if (lk.status === 'running') status = 'Looking up on MusicBrainz…';
      else if (matched) status = `Matched: ${lk.title} · ${lk.artist}${lk.year ? ` (${lk.year})` : ''}`;
      else if (lk.status === 'failed') status = "MusicBrainz did not answer (busy or offline); the copy tries again, and otherwise uses the disc's own text";
      else status = "No MusicBrainz match; using the disc's own text";
    }
    if (info && info.note && !matched) status += (status ? ' ' : '') + info.note;
    const cover = matched && lk.cover ? `<img class="cover" src="${lk.cover}" alt="Cover art" width="72" height="72">` : '';
    const listing = info ? `<div class="card grow" style="background:var(--bg)">
          <div class="disc-head">${cover}<div><strong>${esc(title || 'Untitled disc')}</strong>${artist ? ` <span class="muted">· ${esc(artist)}</span>` : ''}
          <div class="muted" id="lkstatus" role="status" style="margin-top:2px">${esc(status)}</div></div></div>
          <div class="muted" style="margin:6px 0">${areas.map(a => `${areaName(a)} (${a.channels} ch, ${a.tracks.length} tracks)`).join(', ') || 'No areas'}${areas.length > 1 ? `<label class="f" style="display:inline-flex;margin-left:14px">Area <select id="area">${areas.map(a => `<option value="${a.area}" ${!both && a.area === cur.area ? 'selected' : ''}>${areaName(a)}</option>`).join('')}<option value="both" ${both ? 'selected' : ''}>Both</option></select></label>` : ''}</div>
          ${shown.length ? `<div class="list">${shown.map(a => `<table class="tracks">${both ? `<caption class="muted" style="text-align:left">${areaName(a)}</caption>` : ''}<tbody>${a.tracks.map(t => `<tr><td class="n">${t.number}</td><td class="t">${esc(t.title || 'Track ' + t.number)}</td><td class="d">${fmtSecs(t.seconds)}</td></tr>`).join('')}</tbody><tfoot><tr><td></td><td class="t muted">${a.tracks.length} tracks</td><td class="d">${fmtSecs(secs(a))}</td></tr></tfoot></table>`).join('')}</div>` : ''}</div>` : '';
    const err = d.err ? `<p style="color:var(--bad,#c33);margin:8px 0 0">${esc(d.err)}</p>` : '';
    let body;
    if (d.tab === 'iso') {
      body = d.iso ? `<div class="row"><span class="path" style="max-width:60ch" title="${esc(d.iso)}">${esc(d.iso.split(/[\\/]/).pop())}</span><button class="btn" id="isopick">Choose another…</button></div>${err}` : err;
    } else {
      body = `<div class="row"><label class="f">Address<input type="text" id="host" value="${esc(d.host)}" placeholder="PS3 address"></label><label class="f">Port<input type="number" id="port" value="${d.port}" style="min-width:90px;width:90px"></label><button class="btn primary" id="conn" style="align-self:flex-end" ${d.connecting ? 'disabled' : ''}>${d.connecting ? 'Connecting…' : 'Connect'}</button></div><p class="muted" style="margin:8px 0 0">The disc is read only from this address. The connection has no password and no encryption: use it only on a network you trust.</p>${err}`;
    }
    const res = job && st.results.find(r => r.id === d.jobId);
    let prog = '';
    if (job && ['queued', 'running'].includes(job.state)) {
      prog = `<progress max="100" ${job.pct > 0 ? `value="${job.pct}"` : ''} aria-label="Copy progress"></progress> <span class="state ${job.state}">${job.pct > 0 ? Math.round(job.pct) + '%' : 'Starting…'}</span><span class="muted line">${esc(job.message)}</span>`;
    } else if (job && res) {
      const s = res.data && res.data.written !== undefined ? summaryText(res.data) : res.outcome === 'failed' ? (res.error || res.detail) : res.outcome === 'cancelled' ? 'Cancelled' : res.detail;
      prog = `<span class="state ${job.state}">${job.state[0].toUpperCase() + job.state.slice(1)}</span><span class="summary" role="status">${esc(s)}</span>${res.out_dir ? '<button class="btn small" id="opencopy">Open folder</button>' : ''}`;
    }
    const running = job && ['queued', 'running'].includes(job.state);
    return [`<h1>Copy a disc</h1><p class="sub">Read a disc image, or a disc in a PS3 over the network.</p>
    <div class="card top"><div class="tabs" role="tablist">
      <button class="tab" role="tab" data-t="iso" aria-selected="${d.tab === 'iso'}">ISO file</button>
      <button class="tab" role="tab" data-t="ps3" aria-selected="${d.tab === 'ps3'}">PS3 / SACD Ripper</button></div>${body}</div>
    ${listing || (d.tab === 'iso' ? `<div class="card grow"><div class="list drop" id="drop"><div class="cta"><button class="btn primary big" id="isopick">Choose ISO…</button><p class="muted">or drop an SACD ISO here</p></div></div></div>` : '<div class="card grow"><div class="empty">Connect to the PS3 to list its disc.</div></div>')}
    <div class="actions">
    <div class="row"><label class="f">Format<select id="fmt"><option value="dsf" ${d.fmt === 'dsf' ? 'selected' : ''}>DSF</option><option value="dff" ${d.fmt === 'dff' ? 'selected' : ''}>DFF</option></select></label>
      <label class="row" style="gap:6px"><input type="checkbox" id="lookup" ${d.lookup ? 'checked' : ''}> Look up names and cover art (MusicBrainz)</label></div>
    <div class="row"><button class="btn primary" id="copy" ${info && !running && !d.checking ? '' : 'disabled'}>${d.checking ? 'Checking…' : 'Copy'}</button>${running ? '<button class="btn" id="stop">Cancel</button>' : ''}<span class="spacer"></span>${saveTo(!!res)}</div>
    ${prog ? `<div class="row progline">${prog}</div>` : ''}</div>`,
    () => {
      document.querySelectorAll('.tab').forEach(t => t.onclick = () => { d.tab = t.dataset.t; d.err = ''; render(); });
      $('#fmt').onchange = e => { d.fmt = e.target.value; };
      $('#lookup').onchange = async e => {
        d.lookup = e.target.checked;
        if (d.lookup) await startLookup(d); else { const k = discKey(d); if (k) await shell.lookupCancel(k); d.lk = null; }
        render();
      };
      $('#outbtn').onclick = pickOut;
      if ($('#openout')) $('#openout').onclick = () => openFolder(st.outDir);
      if ($('#opencopy')) $('#opencopy').onclick = () => openFolder(res.out_dir);
      if ($('#area')) $('#area').onchange = e => { d.area = e.target.value; render(); };
      if ($('#isopick')) $('#isopick').onclick = async () => { const s = await shell.openIso(); if (s) await loadIso(s); };
      if ($('#conn')) $('#conn').onclick = async () => {
        d.host = $('#host').value.trim(); d.port = +$('#port').value; d.ps3info = null; d.err = ''; d.lk = null;
        if (!d.host) { d.err = 'Enter the PS3 address.'; render(); return; }
        if (!Number.isInteger(d.port) || d.port < 1 || d.port > 65535) { d.err = 'The port must be a number from 1 to 65535.'; render(); return; }
        d.connecting = true; render();
        try { d.ps3info = await shell.probePs3(d.host, d.port); pickArea(d.ps3info); await startLookup(d); } catch (e) { d.err = String(e); }
        d.connecting = false; render();
      };
      if ($('#stop')) $('#stop').onclick = () => shell.cancel(d.jobId);
      $('#copy').onclick = async () => {
        const spec = d.tab === 'iso'
          ? { kind: 'disc_iso', iso: d.iso, out_dir: st.outDir, area: d.area, tracks: [], container: d.fmt, lookup: d.lookup }
          : { kind: 'disc_ps3', host: d.host, port: d.port, out_dir: st.outDir, area: d.area, tracks: [], container: d.fmt, lookup: d.lookup };
        d.checking = true; render();
        const choice = await chooseExisting([spec]);
        d.checking = false;
        if (choice) d.jobId = await shell.submit({ ...spec, existing: choice });
        render();
      };
    }];
  },
  Results() {
    const rows = st.results.slice().reverse().map(r => {
      const i = st.results.indexOf(r);
      const out = r.outcome === 'done' ? 'Done' : r.outcome === 'cancelled' ? 'Cancelled' : 'Failed';
      const why = r.outcome === 'failed' ? r.error || r.detail : r.detail;
      return `<tr><td title="${esc(r.input)}">${esc(r.name)}</td><td>${esc(kindName[r.kind] || r.kind)}</td><td>${esc(r.preset)}</td><td title="${esc(r.output)}">${esc(base(r.output))}</td><td>${fmtDur(r.duration_ms)}</td><td><span class="state ${r.outcome}" title="${esc(why)}">${out}</span></td><td><button class="btn small" data-i="${i}" aria-label="Open folder for ${esc(r.name)}">Open folder</button></td></tr>`;
    }).join('');
    return [`<h1>Results</h1><p class="sub">Jobs finished in this session.</p><div class="card grow"><div class="list">${st.results.length ? `<table><thead><tr><th>Input</th><th>Job</th><th>Preset</th><th>Output</th><th>Time</th><th>Outcome</th><th></th></tr></thead><tbody>${rows}</tbody></table>` : '<div class="empty">Nothing yet. Finished jobs show up here.</div>'}</div></div>`,
    () => document.querySelectorAll('[data-i]').forEach(b => b.onclick = () => openFolder(st.results[+b.dataset.i].out_dir))];
  },
};

function render() {
  const [html, wire] = pages[st.page]();
  const main = $('#main');
  const keep = document.activeElement && document.activeElement.id;
  main.className = st.page === 'Measure' ? 'scrolls' : '';
  main.innerHTML = html; wire();
  if (keep && document.getElementById(keep) && !document.getElementById(keep).disabled) document.getElementById(keep).focus();
}

// ---- boot
(async function () {
  buildNav();
  st.outDir = await shell.defaultOutput();
  HOME = st.outDir.replace(/[\\/]Music[\\/]DSD Toolbox$/, '');
  const about = $('#aboutbtn'); if (about) about.onclick = () => $('#about').showModal();
  const snap = await shell.snapshot();
  snap.jobs.forEach(j => st.jobs[j.id] = j); st.results = snap.results;
  st.measure.status = await shell.measureStatus();
  go(PAGES[0]);
  shell.onJob(onJob);
  shell.onResult(r => { st.results.push(r); if (st.page !== 'Results') { st.unseen = (st.unseen || 0) + 1; updateBadge(); } if (['Results', 'Measure', 'Convert', 'Upsample', 'Copy a disc'].includes(st.page)) render(); });
  shell.onLookup(i => {
    const d = st.disc;
    if (!d.lookup || i.key !== discKey(d)) return;
    d.lk = i;
    const typing = document.activeElement && ['INPUT', 'SELECT'].includes(document.activeElement.tagName);
    if (st.page === 'Copy a disc' && !typing) render();
  });
  // the file manager's "Open With": a file on the command line, or handed over by a second launch
  const openFile = async f => { if (/\.iso$/i.test(f)) await loadIso(f); else toast('DSD Toolbox opens disc images (.iso) this way.'); };
  shell.onOpenFile(openFile);
  const first = await shell.takeOpenFile();
  if (first) await openFile(first);
  shell.onRemoved(id => { delete st.jobs[id]; });
  shell.onDrop((type, paths) => {
    const el = $('#drop');
    if (type === 'over' && el) el.classList.add('over');
    else if (type === 'leave' && el) el.classList.remove('over');
    else if (type === 'drop') {
      if (el) el.classList.remove('over');
      if (st.page === 'Convert' || st.page === 'Upsample') addFiles(activeList(), paths);
      else if (st.page === 'Copy a disc') { const iso = paths.find(p => /\.iso$/i.test(p)); if (iso) loadIso(iso); }
    }
  });
  shell.onMenu(async id => {
    if (id === 'add') await addFilesHere();
    else if (id === 'out') pickOut();
    else if (id === 'about') $('#about').showModal();
  });
  const demo = await shell.demoFiles();
  if (demo.length) { await addFiles(st.convert, demo); await addFiles(st.upsample, demo); }
})();
