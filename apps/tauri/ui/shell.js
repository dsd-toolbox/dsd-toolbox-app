// The only file that touches the Tauri API. An Electron wrapper would provide the same
// window.shell object (via preload) and leave index.html, style.css and app.js unchanged.
// Browser preview only: pretends to run jobs so the layout can be checked. Not used in the app.
function previewCore() {
  const L = { job: [], result: [], removed: [] }; let next = 1; const jobs = {}; let results = [];
  const emit = (t, d) => L[t].forEach(f => f(d));
  const base = p => p.split(/[\\/]/).pop();
  return {
    snapshot: async () => ({ jobs: Object.values(jobs), results }),
    submit: async spec => {
      const id = next++; const name = base(spec.input || spec.iso || 'job');
      const j = jobs[id] = { id, kind: spec.kind, spec, name, input: spec.input || spec.iso || '', preset: 'preview', state: 'running', pct: 0, message: '', elapsed_ms: 0 };
      emit('job', { ...j });
      const iv = setInterval(() => {
        j.pct += 10; if (j.pct >= 100) { clearInterval(iv); j.state = 'done'; j.pct = 100;
          const r = { id, kind: spec.kind, name, input: j.input, preset: j.preset, output: '/path/to/Music/DSD Toolbox/' + name + '.out', outputs: [], out_dir: '/path/to/Music/DSD Toolbox', duration_ms: 1000, outcome: 'done', detail: 'preview only' };
          results.push(r); emit('result', r); }
        emit('job', { ...j });
      }, 200);
      return id;
    },
    cancel: async id => { if (jobs[id]) { jobs[id].state = 'cancelled'; emit('job', { ...jobs[id] }); } },
    cancelAll: async () => {}, removeJob: async id => { delete jobs[id]; emit('removed', id); }, retry: async () => null,
    probeIso: async () => ({ title: 'Example Quartet: Test Album', areas: [{ area: 'stereo', channels: 2, tracks: [{ number: 1, title: 'One', seconds: 200 }, { number: 2, title: 'Two', seconds: 180 }] }] }),
    ps3Status: async () => ({ reachable: false, message: 'preview', tool: { installed: true, problem: '' } }),
    lookupIso: async () => {}, lookupPs3: async () => {}, lookupCancel: async () => {}, checkExisting: async specs => ({ total: specs.length, existing: 0, folder: '' }),
    probePs3: async () => ({ title: 'Example Quartet: Test Album', areas: [{ area: 'stereo', channels: 2, tracks: [{ number: 1, title: 'One', seconds: 200 }] }] }),
    measureStatus: async () => ({ tool: { installed: false, problem: '' }, converters: [] }),
    onJob: f => L.job.push(f), onLookup() {}, onResult: f => L.result.push(f), onRemoved: f => L.removed.push(f),
  };
}
(function () {
  async function copyFallback(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        return;
      } catch (_) {}
    }
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand && document.execCommand('copy');
    ta.remove();
    if (!ok) throw new Error('clipboard unavailable');
  }
  const T = window.__TAURI__;
  if (!T) {  // browser preview (open ui/index.html in Firefox): fake answers, no files touched
    const demo = ['/path/to/Music/demo-1khz.dsf', '/path/to/Music/demo-440hz.dsf'];
    window.shell = {
      name: 'preview',
      openFiles: async () => demo, openIso: async () => '/path/to/Music/demo.iso',
      openFolder: async () => '/path/to/Music/DSD Toolbox', fileSize: async () => 1500000,
      showFolder: async () => {}, defaultOutput: async () => '/path/to/Music/DSD Toolbox',
      copyText: async text => copyFallback(text),
      demoFiles: async () => demo, notify: async (t, b) => console.log('notify', t, b),
      onDrop() {}, onMenu() {}, onOpenFile() {}, takeOpenFile: async () => null,
      ...previewCore(),
    };
    return;
  }
  const invoke = T.core.invoke;
  window.shell = {
    name: 'tauri',
    async openFiles(exts) {
      const s = await T.dialog.open({ multiple: true, filters: [{ name: 'Audio', extensions: exts || ['dsf', 'dff'] }] });
      return s ? [].concat(s) : [];
    },
    async openIso() {
      return (await T.dialog.open({ filters: [{ name: 'Disc image', extensions: ['iso'] }] })) || null;
    },
    async openFolder(defaultPath) {
      return (await T.dialog.open({ directory: true, defaultPath: defaultPath || undefined })) || null;
    },
    fileSize: path => invoke('file_size', { path }),
    showFolder: path => invoke('open_folder', { path }),
    copyText: text => copyFallback(text),
    defaultOutput: () => invoke('default_output'),
    demoFiles: () => invoke('demo_files'),
    snapshot: () => invoke('snapshot'),
    submit: spec => invoke('submit', { spec }),
    cancel: id => invoke('cancel', { id }),
    cancelAll: () => invoke('cancel_all'),
    removeJob: id => invoke('remove_job', { id }),
    retry: id => invoke('retry', { id }),
    probeIso: path => invoke('probe_iso', { path }),
    ps3Status: (host, port) => invoke('ps3_status', { host, port }),
    probePs3: (host, port) => invoke('probe_ps3', { host, port }),
    measureStatus: () => invoke('measure_status'),
    lookupIso: path => invoke('lookup_iso', { path }),
    lookupPs3: (host, port) => invoke('lookup_ps3', { host, port }),
    lookupCancel: key => invoke('lookup_cancel', { key }),
    checkExisting: specs => invoke('check_existing', { specs }),
    takeOpenFile: () => invoke('take_open_file'),
    onLookup: cb => T.event.listen('lookup', e => cb(e.payload.data)),
    onOpenFile: cb => T.event.listen('open-file', e => cb(e.payload)),
    onJob: cb => T.event.listen('job', e => cb(e.payload.data)),
    onResult: cb => T.event.listen('result', e => cb(e.payload.data)),
    onRemoved: cb => T.event.listen('removed', e => cb(e.payload.data)),
    async notify(title, body) {
      let ok = await T.notification.isPermissionGranted();
      if (!ok) ok = (await T.notification.requestPermission()) === 'granted';
      if (ok) T.notification.sendNotification({ title, body });
    },
    // cb(type, paths): type is 'over' | 'leave' | 'drop'
    onDrop(cb) { T.webview.getCurrentWebview().onDragDropEvent(e => cb(e.payload.type, e.payload.paths || [])); },
    // cb(id): id is 'add' | 'out' | 'about'
    onMenu(cb) { T.event.listen('menu', e => cb(e.payload)); },
  };
})();
