import assert from 'node:assert/strict';
import test from 'node:test';
import { useCodexPelicanStore as store } from '../../../stores/useCodexPelicanStore.ts';
import {
  normalizePelicanPlatform,
  pelicanDefaultModel,
  pelicanPlatformLabel,
  pelicanSupportsDirectAccounts,
  type CodexPelicanBatch,
} from '../../../types/codexPelican.ts';

test.beforeEach(() => store.setState(store.getInitialState(), true));

test('multi-platform openForPlatform selects direct accounts for tier 1/2 and custom mode for tier 3', () => {
  store.getState().openForPlatform('antigravity', ['ag-1']);
  assert.equal(store.getState().platform, 'antigravity');
  assert.equal(store.getState().sourceMode, 'accounts');
  assert.deepEqual(store.getState().selectedAccountIds, ['ag-1']);
  assert.equal(store.getState().draft.model, pelicanDefaultModel('antigravity'));

  store.getState().openForPlatform('github_copilot', ['gh-1']);
  assert.equal(store.getState().platform, 'github_copilot');
  assert.equal(store.getState().sourceMode, 'accounts');
  assert.equal(store.getState().draft.model, 'gpt-4.1');

  store.getState().openForPlatform('cursor', ['cur-1']);
  assert.equal(store.getState().platform, 'cursor');
  assert.equal(store.getState().sourceMode, 'custom');
  assert.equal(pelicanSupportsDirectAccounts('cursor'), false);
  assert.equal(pelicanPlatformLabel('cursor'), 'Cursor');

  store.getState().open(['codex-1']);
  assert.equal(store.getState().platform, 'codex');
  assert.equal(store.getState().sourceMode, 'accounts');
  assert.equal(store.getState().draft.model, pelicanDefaultModel('codex'));
});

test('editBatch restores platform and custom endpoint without leaking keys', () => {
  const customBatch: CodexPelicanBatch = {
    id: 'b1',
    platform: 'cursor',
    customEndpoint: {
      label: 'My Proxy',
      baseUrl: 'https://proxy.example.com/v1',
      wireApi: 'anthropic',
      authScheme: 'x-api-key',
    },
    revision: 2,
    createdAt: 100,
    status: 'completed',
    prompt: 'Test prompt',
    model: 'claude-sonnet-4-5',
    effort: 'medium',
    concurrency: 1,
    items: [
      { id: 'i1', accountId: 'custom_endpoint', accountEmail: 'My Proxy', status: 'completed', hasHtml: false },
    ],
  };

  store.getState().editBatch(customBatch);
  const state = store.getState();
  assert.equal(state.platform, 'cursor');
  assert.equal(state.sourceMode, 'custom');
  assert.equal(state.customEndpoint.baseUrl, 'https://proxy.example.com/v1');
  assert.equal(state.customEndpoint.wireApi, 'anthropic');
  assert.equal(state.customEndpoint.authScheme, 'x-api-key');
  assert.equal(state.customEndpoint.apiKey, '');
  assert.equal(normalizePelicanPlatform('github-copilot'), 'github_copilot');
  assert.equal(normalizePelicanPlatform('unknown'), 'codex');
});

test('running a test on one platform never blocks opening or running tests on other platforms', () => {
  const codexRunning: CodexPelicanBatch = {
    id: 'codex-batch',
    revision: 1,
    createdAt: 100,
    status: 'running',
    prompt: 'Test',
    model: 'gpt-6-astra',
    effort: 'medium',
    concurrency: 3,
    items: [{ id: 'c1', accountId: 'acc-c1', accountEmail: 'c1@example.com', status: 'running', hasHtml: false }],
  };
  const agRunning: CodexPelicanBatch = {
    id: 'ag-batch',
    platform: 'antigravity',
    revision: 1,
    createdAt: 200,
    status: 'running',
    prompt: 'Test',
    model: 'gemini-3.1-pro-high',
    effort: 'medium',
    concurrency: 2,
    items: [{ id: 'a1', accountId: 'acc-a1', accountEmail: 'a1@example.com', status: 'running', hasHtml: false }],
  };

  store.getState().resumeBatch(codexRunning);
  assert.equal(store.getState().view, 'results');
  assert.equal(store.getState().batch?.id, 'codex-batch');

  // Minimize and open Antigravity while Codex is still running -> must enter Antigravity setup.
  store.getState().minimize();
  store.getState().openForPlatform('antigravity', ['acc-a1']);
  assert.equal(store.getState().visible, true);
  assert.equal(store.getState().view, 'setup');
  assert.equal(store.getState().platform, 'antigravity');
  assert.equal(store.getState().batch, null);

  // Start Antigravity while Codex is running -> both batches coexist in activeByPlatform.
  store.getState().resumeBatch(agRunning);
  assert.equal(store.getState().activeByPlatform.codex?.id, 'codex-batch');
  assert.equal(store.getState().activeByPlatform.antigravity?.id, 'ag-batch');
  assert.equal(store.getState().batch?.id, 'ag-batch');

  // Streaming progress for Codex updates activeByPlatform.codex without stealing Antigravity's view.
  store.getState().receive({ ...codexRunning, revision: 2 });
  assert.equal(store.getState().activeByPlatform.codex?.revision, 2);
  assert.equal(store.getState().batch?.id, 'ag-batch');

  // Opening a third platform (Kiro) still enters Kiro setup cleanly.
  store.getState().openForPlatform('kiro', ['acc-k1']);
  assert.equal(store.getState().view, 'setup');
  assert.equal(store.getState().platform, 'kiro');

  // Returning to Codex opens Codex's running results; returning to Antigravity opens Antigravity's results.
  store.getState().open(['acc-c1']);
  assert.equal(store.getState().view, 'results');
  assert.equal(store.getState().batch?.id, 'codex-batch');
  assert.equal(store.getState().batch?.revision, 2);

  store.getState().openForPlatform('antigravity', ['acc-a1']);
  assert.equal(store.getState().view, 'results');
  assert.equal(store.getState().batch?.id, 'ag-batch');

  // Removing Antigravity keeps Codex active.
  store.getState().removeBatch('ag-batch');
  assert.equal(store.getState().activeByPlatform.antigravity, undefined);
  assert.equal(store.getState().activeByPlatform.codex?.id, 'codex-batch');
  assert.equal(store.getState().active?.id, 'codex-batch');
});
