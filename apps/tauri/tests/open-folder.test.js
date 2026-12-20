'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');

const { createOpenFolderHandler } = require('../ui/open-folder.js');

function makeUi() {
  return {
    banner: { hidden: true },
    message: { textContent: '' },
    path: { textContent: '', hidden: false, title: '' },
    copyBtn: { hidden: false, textContent: 'Copy path', disabled: false, onclick: null },
    dismissBtn: { onclick: null },
  };
}

test('rejected showFolder displays message, exact path, and copy button', async () => {
  const ui = makeUi();
  const folder = '/tmp/Music/DSD Toolbox';
  const handler = createOpenFolderHandler({
    showFolder: async () => { throw new Error('portal refused'); },
    copyText: async () => {},
    ui,
    notify: () => {},
  });

  const ok = await handler.open(folder);
  assert.equal(ok, false);
  assert.equal(ui.banner.hidden, false);
  assert.match(ui.message.textContent, /Could not open folder/i);
  assert.match(ui.message.textContent, /portal refused/);
  assert.equal(ui.path.textContent, folder);
  assert.equal(ui.path.hidden, false);
  assert.equal(ui.copyBtn.hidden, false);
  assert.equal(ui.copyBtn.textContent, 'Copy path');
});

test('successful showFolder hides any previous error banner', async () => {
  const ui = makeUi();
  let fail = true;
  const handler = createOpenFolderHandler({
    showFolder: async () => { if (fail) throw 'no handler'; },
    copyText: async () => {},
    ui,
  });

  await handler.open('/tmp/out');
  assert.equal(ui.banner.hidden, false);

  fail = false;
  const ok = await handler.open('/tmp/out');
  assert.equal(ok, true);
  assert.equal(ui.banner.hidden, true);
});

test('empty path shows error without calling showFolder or showing copy button', async () => {
  const ui = makeUi();
  let called = false;
  const handler = createOpenFolderHandler({
    showFolder: async () => { called = true; },
    copyText: async () => {},
    ui,
  });

  const ok = await handler.open('');
  assert.equal(ok, false);
  assert.equal(called, false);
  assert.equal(ui.banner.hidden, false);
  assert.match(ui.message.textContent, /No folder path/i);
  assert.equal(ui.copyBtn.hidden, true);
});

test('copy button copies exact path and reports success or failure', async () => {
  const ui = makeUi();
  const folder = '/tmp/DSD Toolbox/Album Name';
  let copied = '';
  const notices = [];
  let shouldFail = false;

  const handler = createOpenFolderHandler({
    showFolder: async () => { throw new Error('failed'); },
    copyText: async text => {
      if (shouldFail) throw new Error('clipboard denied');
      copied = text;
    },
    ui,
    notify: msg => notices.push(msg),
  });

  await handler.open(folder);
  assert.equal(await ui.copyBtn.onclick(), true);
  assert.equal(copied, folder);
  assert.equal(ui.copyBtn.textContent, 'Copied');
  assert.ok(notices.some(n => /copied/i.test(n)));

  shouldFail = true;
  assert.equal(await ui.copyBtn.onclick(), false);
  assert.equal(ui.copyBtn.textContent, 'Copy failed');
  assert.ok(notices.some(n => /Could not copy path/i.test(n)));

  ui.dismissBtn.onclick();
  assert.equal(ui.banner.hidden, true);
});

test('every Open folder button in app.js goes through openFolder()', () => {
  const appJs = fs.readFileSync(path.join(__dirname, '../ui/app.js'), 'utf8');
  const directCalls = appJs.match(/shell\.showFolder\s*\(/g) || [];
  assert.equal(directCalls.length, 1, 'only openFolderAction wrapper should call shell.showFolder');
  assert.match(appJs, /\$\('#openout'\)\.onclick = \(\) => openFolder\(/);
  assert.match(appJs, /\$\('#openq'\)\.onclick = \(\) => \{[^}]*openFolder\(/);
  assert.match(appJs, /\$\('#opencopy'\)\.onclick = \(\) => openFolder\(/);
  assert.match(appJs, /querySelectorAll\('\[data-i\]'\)\.forEach\(b => b\.onclick = \(\) => openFolder\(/);
});
