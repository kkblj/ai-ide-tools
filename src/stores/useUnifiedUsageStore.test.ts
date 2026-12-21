import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';
import { deferred } from '../../tests/helpers/reactHookHarness';

function setup() {
  const sync = deferred<any>();
  let syncCalls = 0;
  const queries: any[] = [];
  const service = {
    normalizeUsagePlatformKey: (value: string | null) => value,
    syncAndQueryUnifiedUsage: () => { syncCalls++; return sync.promise; },
    queryUnifiedUsage: async (query: any) => { queries.push(query); return { platform: query.platform }; },
  };
  const source = readFileSync(new URL('./useUnifiedUsageStore.ts', import.meta.url), 'utf8');
  const compiled = ts.transpileModule(source, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
  } }).outputText;
  const exports: any = {};
  const require = createRequire(import.meta.url);
  runInNewContext(compiled, { exports, require: (name: string) =>
    name === '../services/unifiedUsageService' ? service : require(name) });
  return { store: exports.useUnifiedUsageStore, sync, queries, syncCalls: () => syncCalls };
}

test('changing account scope during sync releases the spinner and reloads the latest scope', async () => {
  const { store, sync, queries } = setup();
  const pending = store.getState().syncAndLoad();
  store.getState().setScope('deepseek', 'shared-id');
  sync.resolve({ report: { platform: 'old' }, sync: { inserted: 1 } });
  await pending;
  assert.equal(store.getState().syncing, false);
  assert.equal(store.getState().loading, false);
  assert.equal(store.getState().hasAutoSynced, true);
  assert.equal(store.getState().report.platform, 'deepseek');
  assert.equal(queries.length, 2);
  assert.equal(queries[1].accountId, 'shared-id');
});

test('failed sync after a newer query releases the spinner without replacing its report', async () => {
  const { store, sync } = setup();
  const pending = store.getState().syncAndLoad();
  store.getState().setScope('kiro', 'a');
  sync.reject(new Error('scan failed'));
  await pending;
  assert.equal(store.getState().syncing, false);
  assert.equal(store.getState().report.platform, 'kiro');
});

test('duplicate initial sync calls do not run concurrent scans', async () => {
  const { store, sync, syncCalls } = setup();
  const first = store.getState().ensureInitialSync();
  const second = store.getState().ensureInitialSync();
  assert.equal(syncCalls(), 1);
  sync.resolve({ report: {}, sync: {} });
  await Promise.all([first, second]);
  assert.equal(store.getState().syncing, false);
});

test('silentSyncAndLoad refreshes report without toggling spinners and deduplicates concurrent polls', async () => {
  const { store, sync, syncCalls } = setup();
  const first = store.getState().silentSyncAndLoad();
  const second = store.getState().silentSyncAndLoad();
  assert.equal(syncCalls(), 1);
  assert.equal(store.getState().syncing, false);
  assert.equal(store.getState().loading, false);
  sync.resolve({ report: { recentLogs: { total: 5, items: [] } }, sync: { imported: 2 } });
  await Promise.all([first, second]);
  assert.equal(store.getState().report.recentLogs.total, 5);
  assert.equal(store.getState().hasAutoSynced, true);
  assert.equal(store.getState().error, null);
});

test('silentSyncAndLoad ignores transient errors without clobbering existing report', async () => {
  const { store, sync } = setup();
  store.setState({ report: { kept: true } });
  const pending = store.getState().silentSyncAndLoad();
  sync.reject(new Error('transient io busy'));
  await pending;
  assert.equal(store.getState().report.kept, true);
  assert.equal(store.getState().error, null);
});

test('preloadOnStartup hydrates cached report immediately and handleBackgroundSynced refreshes when new rows arrive', async () => {
  const { store, queries } = setup();
  await store.getState().preloadOnStartup();
  assert.equal(queries.length, 1);
  assert.ok(store.getState().report != null);
  assert.equal(store.getState().loading, false);

  await store.getState().handleBackgroundSynced({
    imported: 4,
    filesScanned: 2,
    sourcesSynced: ['codex_session'],
    errors: [],
    lastSyncedAt: Math.floor(Date.now() / 1000),
    rebuilt: false,
  });
  assert.equal(queries.length, 2);
  assert.equal(store.getState().hasAutoSynced, true);
  assert.equal(store.getState().lastSync?.imported, 4);
});

test('ensureInitialSync paints cached SQLite report immediately while background sync is still running', async () => {
  const { store, sync, queries } = setup();
  const pending = store.getState().ensureInitialSync();
  // Let the fast cache preview microtask resolve before the disk sync finishes
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(queries.length, 1);
  assert.ok(store.getState().report != null);
  assert.equal(store.getState().syncing, true);

  sync.resolve({ report: { platform: 'fresh' }, sync: { imported: 1 } });
  await pending;
  assert.equal(store.getState().report.platform, 'fresh');
  assert.equal(store.getState().syncing, false);
  assert.equal(store.getState().hasAutoSynced, true);
});
