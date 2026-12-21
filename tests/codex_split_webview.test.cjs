const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const base = path.join(__dirname, '../src-tauri/src/modules/codex_app_enhancements');
function load(root = {}) {
  root.window = root;
  const context = vm.createContext({ window: root, URL });
  for (const name of ['predictions_rspack', 'service_rspack']) {
    vm.runInContext(fs.readFileSync(path.join(base, name + '.js'), 'utf8'), context);
  }
  return root.__cockpitPredictionRspack.chunkReader;
}

test('template runtime resolves JS only, rejects ambiguous hashes and validates chunk IDs', () => {
  const reader = load();
  const html = '<script src="/assets/1.abc.js"></script>';
  const js = 'r.u=x=>42===x?`assets/${x}.abcd.js`:`assets/async/${x}.${({2:"aabb",3:"ccdd"})[x]}.js`';
  const css = 'r.miniCssF=x=>`assets/async/${x}.${({2:"ddff",4:"ffee"})[x]}.css`';
  const assets = reader(html, url => url.includes('/async/') ? 'export const __rspack_esm_ids=[2];' : js + ';' + css);
  assert.equal(assets(2).url, 'app://-/assets/async/2.aabb.js');
  assert.throws(() => assets(3), /unsupported-chunk/);
  assert.equal(assets.has(4), false);
  assert.equal(assets.has(42), false);
  const conflict = reader(html, () => js + ';' + js.replace('aabb', 'eeee'));
  assert.equal(conflict.has(2), false);
  assert.equal(conflict.has(3), true);
  assert.equal(reader(html, () => js.replace('[x]', '[y]')).has(2), false);
});

// Point COCKPIT_WEBVIEW_ASAR at a split desktop installation. Only the
// project's own JS runs. Installed JS is read as data, never evaluated.
const file = process.env.COCKPIT_WEBVIEW_ASAR;
if (file) test('installed split renderer uses the packaged JS manifest and honors its actual CSP', async t => {
  const fd = fs.openSync(file, 'r');
  t.after(() => fs.closeSync(fd));
  const size = fs.fstatSync(fd).size;
  function bytes(start, length) {
    assert.ok(Number.isSafeInteger(start) && start >= 0 && Number.isSafeInteger(length) &&
      length >= 0 && length <= 32 * 1024 * 1024 && start + length <= size);
    const data = Buffer.alloc(length);
    assert.equal(fs.readSync(fd, data, 0, length, start), length);
    return data;
  }
  const prefix = bytes(0, 16);
  assert.equal(prefix.readUInt32LE(0), 4);
  const offset = 8 + prefix.readUInt32LE(4);
  const header = JSON.parse(bytes(16, prefix.readUInt32LE(12)));
  const view = header.files.webview.files;
  function read(entry) {
    assert.ok(entry && !entry.unpacked && !entry.link);
    return bytes(offset + Number(entry.offset), entry.size).toString('utf8');
  }
  const assets = view.assets.files;
  const lazy = assets.async.files;
  const html = read(view['index.html']);
  const entries = [...html.matchAll(/<script\b[^>]*\bsrc="\.?\/assets\/(\d+\.[a-f0-9]+\.js)"/g)].map(m => m[1]);
  assert.ok(entries.length > 0);
  const policies = [...html.matchAll(/http-equiv="Content-Security-Policy" content="([^"]+)"/gi)]
    .map(m => ({ content: m[1].replaceAll('&#39;', "'") }));
  assert.ok(policies.length);
  const document = { scripts: entries.map(name => ({ src: 'app://-/assets/' + name })), querySelectorAll: () => policies };
  const root = { document, DOMParser: class { parseFromString() { return document; } },
    __cockpitEnhancements: { nativeFast: true, nativePredictions: true, apiService: true, quotaCompat: true } };
  const reader = load(root);
  const graph = reader(html, url => {
    assert.match(url, /^app:\/\/-\/assets\/(async\/)?\d+\.[a-f0-9]+\.js$/);
    return read((url.includes('/async/') ? lazy : assets)[url.split('/').at(-1)]);
  });
  assert.deepEqual(Array.from(graph.entryScripts), entries);
  const chunks = Object.keys(lazy).filter(name => /^\d+\.[a-f0-9]+\.js$/.test(name));
  const linked = chunks.filter(name => graph.has(name.split('.')[0]));
  assert.ok(linked.length > 0, 'no installed chunks resolved');
  for (const name of linked) assert.equal(graph.urlFor(name.split('.')[0]), 'app://-/assets/async/' + name);
  const host = linked.reduce((a,b) => lazy[a].size > lazy[b].size ? a : b);
  assert.ok(graph(host.split('.')[0]).source.length > 0);
  t.diagnostic(entries.length + ' entries, ' + linked.length + ' mapped JS chunks');
  let reads = 0;
  root.fetch = () => { reads++; throw Error('unexpected fetch'); };
  const api = root.__cockpitServiceRspack;
  const result = await api.verifyRequestedDocument();
  assert.equal(result.reason, 'blob-scripts-blocked-by-csp');
  const startup = api.preload(html, () => { reads++; throw Error('unexpected read'); });
  assert.equal(startup.ok, false);
  assert.equal(startup.speed.reason, result.reason);
  assert.equal(startup.predictions.reason, result.reason);
  assert.equal(reads, 0);
  assert.equal(root.__cockpitEnhancements.nativePatchState, 'unsupported');
  await t.test('isolated Chromium keeps the draft and original DOM on startup and reconnect', () => {
    const profile = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'split-renderer-'));
    try {
      fs.writeFileSync(path.join(profile, 'probe.json'), JSON.stringify({ entries, policies }));
      const env = { ...process.env };
      delete env.ELECTRON_RUN_AS_NODE;
      const result = require('node:child_process').spawnSync(require('electron'),
        [path.join(__dirname, 'helpers/splitRendererProbe.cjs'), profile],
        { env, encoding: 'utf8', windowsHide: true, timeout: 15000, killSignal: 'SIGKILL' });
      if (result.error) throw result.error;
      assert.equal(result.status, 0, result.stderr);
      assert.match(result.stdout, /split-renderer-ok/);
    } finally {
      fs.rmSync(profile, { recursive: true, force: true, maxRetries: 3 });
    }
  });
});
