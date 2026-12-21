import assert from 'node:assert/strict';
import test from 'node:test';
import {
  clearPelicanModelCacheForTests,
  getInitialPelicanModelOptions,
  loadPelicanPlatformModels,
  normalizePelicanModelOptions,
  PELICAN_MODEL_CACHE_FRESH_MS,
  pelicanFallbackModels,
  pelicanModelScopeKey,
} from './pelicanModelCache.ts';
import type { PelicanModelOption } from '../../../types/codexPelican.ts';

function installMockStorage() {
  const store = new Map<string, string>();
  (globalThis as any).localStorage = {
    getItem(key: string) {
      return store.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      store.set(key, value);
    },
    removeItem(key: string) {
      store.delete(key);
    },
    clear() {
      store.clear();
    },
  };
  return store;
}

test.beforeEach(() => {
  installMockStorage();
  clearPelicanModelCacheForTests();
});

test('normalizePelicanModelOptions deduplicates IDs and disambiguates colliding labels', () => {
  const normalized = normalizePelicanModelOptions([
    { id: 'auto', label: 'Auto', recommended: true },
    { id: 'hy4-flash', label: 'Hy4 flash' },
    { id: 'hy4-flash-free', label: 'Hy4 flash' },
    { id: 'hy4-flash', label: 'Ignored duplicate ID' },
    { id: '   ', label: 'Ignored empty ID' },
  ]);

  assert.deepEqual(normalized, [
    { id: 'auto', label: 'Auto', recommended: true },
    { id: 'hy4-flash', label: 'Hy4 flash (hy4-flash)' },
    { id: 'hy4-flash-free', label: 'Hy4 flash (hy4-flash-free)' },
  ]);
});

test('cold start immediately returns non-empty fallback options and collapses personal WorkBuddy scope', () => {
  assert.equal(pelicanModelScopeKey('workbuddy', undefined), 'workbuddy:personal');
  assert.equal(pelicanModelScopeKey('workbuddy', 'personal'), 'workbuddy:personal');
  assert.equal(pelicanModelScopeKey('workbuddy', 'ent-42'), 'workbuddy:ent-42');

  const initial = getInitialPelicanModelOptions('workbuddy', undefined, 1_000);
  assert.equal(initial.fromCache, false);
  assert.equal(initial.isFresh, false);
  assert.ok(initial.options.length > 0);
  assert.equal(initial.options[0].id, 'auto');
});

test('single-flight deduplication, cache persistence across reloads, and stale retention on failure', async () => {
  let now = 10_000;
  let calls = 0;
  let releaseFetch!: (models: PelicanModelOption[]) => void;

  const slowFetcher = () => {
    calls += 1;
    return new Promise<PelicanModelOption[]>((resolve) => {
      releaseFetch = resolve;
    });
  };

  // Two concurrent loads for the same platform/scope coalesce into a single IPC call.
  const firstPromise = loadPelicanPlatformModels('workbuddy', 'acc-1', 'personal', slowFetcher, {
    now: () => now,
  });
  const secondPromise = loadPelicanPlatformModels('workbuddy', 'acc-2', 'personal', slowFetcher, {
    now: () => now,
  });
  assert.equal(calls, 1);

  releaseFetch([
    { id: 'auto', label: 'Auto', recommended: true },
    { id: 'hy4', label: 'Hy4' },
    { id: 'hy4-flash', label: 'Hy4 flash' },
    { id: 'hy4-flash-2', label: 'Hy4 flash' },
  ]);

  const [first, second] = await Promise.all([firstPromise, secondPromise]);
  assert.equal(first.ok, true);
  assert.equal(second.ok, true);
  assert.equal(first.options.length, 4);
  assert.equal(first.options[2].label, 'Hy4 flash (hy4-flash)');
  assert.equal(first.options[3].label, 'Hy4 flash (hy4-flash-2)');

  // Warm hit within TTL does not invoke fetcher again.
  const warm = await loadPelicanPlatformModels('workbuddy', 'acc-3', 'personal', slowFetcher, {
    now: () => now + 1000,
  });
  assert.equal(calls, 1);
  assert.equal(warm.options.length, 4);

  // Simulating app restart (clearing in-memory state only) immediately hydrates from localStorage.
  clearPelicanModelCacheForTests();
  const afterRestart = getInitialPelicanModelOptions('workbuddy', 'personal', now + 2000);
  assert.equal(afterRestart.fromCache, true);
  assert.equal(afterRestart.isFresh, true);
  assert.equal(afterRestart.options.length, 4);
  assert.equal(afterRestart.options[1].id, 'hy4');

  // After TTL expires, if remote fails or returns only static fallback, cached live models are preserved.
  now += PELICAN_MODEL_CACHE_FRESH_MS + 5_000;
  const afterError = await loadPelicanPlatformModels(
    'workbuddy',
    'acc-1',
    'personal',
    async () => {
      throw new Error('network down');
    },
    { now: () => now },
  );
  assert.equal(afterError.ok, false);
  assert.equal(afterError.options.length, 4);
  assert.equal(afterError.options[1].id, 'hy4');

  const afterFallbackOnly = await loadPelicanPlatformModels(
    'workbuddy',
    'acc-1',
    'personal',
    async () => pelicanFallbackModels('workbuddy'),
    { now: () => now },
  );
  assert.equal(afterFallbackOnly.ok, false);
  assert.equal(afterFallbackOnly.options.length, 4);
  assert.equal(afterFallbackOnly.options[1].id, 'hy4');
});

test('cold remote failure or timeout does not poison fresh cache and never returns empty list', async () => {
  let now = 50_000;
  const timedOut = await loadPelicanPlatformModels(
    'workbuddy',
    'acc-1',
    'personal',
    () => new Promise<PelicanModelOption[]>(() => {}),
    { timeoutMs: 25, now: () => now },
  );
  assert.equal(timedOut.ok, false);
  assert.ok(timedOut.options.length > 0);
  assert.equal(timedOut.options[0].id, 'auto');

  // Because fallback was not cached as fresh, the very next call retries immediately.
  let retried = false;
  const recovered = await loadPelicanPlatformModels(
    'workbuddy',
    'acc-1',
    'personal',
    async () => {
      retried = true;
      return [
        { id: 'auto', label: 'Auto', recommended: true },
        { id: 'minimax-m4', label: 'MiniMax-M4' },
      ];
    },
    { now: () => now + 100 },
  );
  assert.equal(retried, true);
  assert.equal(recovered.ok, true);
  assert.equal(recovered.options[1].id, 'minimax-m4');
});
