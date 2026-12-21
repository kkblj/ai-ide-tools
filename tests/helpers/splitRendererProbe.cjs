'use strict';
// Run by codex_split_webview.test.cjs. Only inert script URLs and the actual
// CSP enter Chromium. Never load the installed application or any user data.
const { app, BrowserWindow } = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

async function probe() {
  const profile = process.argv[2];
  assert.ok(path.basename(profile).startsWith('split-renderer-'));
  app.setPath('userData', profile);
  app.commandLine.appendSwitch('disable-background-networking');
  app.commandLine.appendSwitch('disable-component-update');
  app.commandLine.appendSwitch('renderer-process-limit', '1');
  app.disableHardwareAcceleration();
  const { entries, policies } = JSON.parse(fs.readFileSync(path.join(profile, 'probe.json')));
  const escape = text => text.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;');
  const html = '<!doctype html><html><head>' +
    policies.map(p => '<meta http-equiv="Content-Security-Policy" content="' + escape(p.content) + '">').join('') +
    entries.map(name => '<script type="application/inert" src="app://-/assets/' + escape(name) + '"></script>').join('') +
    '</head><body><textarea>draft</textarea></body></html>';
  await app.whenReady();
  const win = new BrowserWindow({ show: false, webPreferences: {
    sandbox: true, contextIsolation: true, nodeIntegration: false, partition: 'split-renderer',
  } });
  const blocked = [];
  win.webContents.session.webRequest.onBeforeRequest((details, done) => {
    const cancel = !details.url.startsWith('data:');
    if (cancel) blocked.push(new URL(details.url).protocol);
    done({ cancel });
  });
  await win.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(html));
  const evaluate = src => win.webContents.executeJavaScript(src);
  const runtime = ['quota', 'predictions_rspack', 'service_rspack'].map(name =>
    fs.readFileSync(path.join(__dirname, '../../src-tauri/src/modules/codex_app_enhancements', name + '.js'), 'utf8')).join('\n;');
  await evaluate(runtime);
  const result = await evaluate(`(async () => {
    const api = window.__cockpitServiceRspack;
    const state = window.__cockpitEnhancements = {nativeFast:true, quotaCompat:true, apiService:true, nativePredictions:true};
    const before = document.documentElement.outerHTML;
    const check = await api.verifyRequestedDocument();
    const startup = api.preload(before, () => {throw Error('unexpected resource read')});
    const retry = await api.verifyRequestedDocument();
    const quota = window.__cockpitQuotaCompat;
    const usage = {rate_limit:{allowed:false}, rate_limit_upsell:{banner_type:'plus_rate_limit_reached'}};
    const raw = JSON.stringify(usage);
    const scope = {host:'local',compatible:true};
    const hidden = [null, {limited:true}].map(image =>
      quota.shouldHideCurrentBanner(scope, 'local', usage, image));
    const official = quota.enabledForComposer('local', {isConfigDataPending:false,
      resolvedConfig:{model_provider:'openai'}}, 'openai', {}, {value:{kind:'local'}});
    return {count: document.scripts.length, check, startup, retry, state, hidden, official,
      usageUnchanged: raw === JSON.stringify(usage),
      unchanged: before === document.documentElement.outerHTML,
      draft: document.querySelector('textarea').value,
      changes: document.querySelectorAll('script[type=importmap],link[rel=modulepreload]').length};
  })()`);
  assert.equal(result.count, entries.length);
  for (const attempt of [result.check, result.startup, result.retry]) {
    assert.equal(attempt.ok, false);
    assert.equal(attempt.reason, 'blob-scripts-blocked-by-csp');
  }
  assert.equal(result.state.nativePatchState, 'unsupported');
  assert.equal(result.state.nativePredictionPatchState, 'unsupported');
  assert.equal(result.official, false);
  assert.deepEqual(result.hidden, [false, false]);
  assert.equal(result.usageUnchanged, true);
  assert.equal(result.changes, 0);
  assert.equal(result.unchanged, true);
  assert.equal(result.draft, 'draft');
  assert.deepEqual(blocked, []);
  win.destroy();
  console.log('split-renderer-ok');
}
probe().then(() => app.exit(0), error => { console.error(error.stack); app.exit(1); });
