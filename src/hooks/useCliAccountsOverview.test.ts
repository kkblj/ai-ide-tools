import assert from 'node:assert/strict';
import test from 'node:test';
import { deferred, loadHookModule, settlePromises } from '../../tests/helpers/reactHookHarness';
import { CLI_PLATFORM_IDS, type CliAccountState, type CliPlatformId } from '../types/cliAccounts';

function state(id: string): CliAccountState {
  return { accounts: [], currentAccountId: id, executable: null, configuredExecutable: '' };
}

test('CLI overview keeps successful platform state, rejects stale refreshes, and removes listeners', async () => {
  const pending: Array<{ platform: CliPlatformId; result: ReturnType<typeof deferred<CliAccountState>> }> = [];
  const listeners = new Map<string, () => void>();
  const h = loadHookModule(new URL('./useCliAccountsOverview.ts', import.meta.url), {
    '../types/cliAccounts': { CLI_PLATFORM_IDS },
    '../services/cliAccountService': { listAccounts: (platform: CliPlatformId) => {
      const result = deferred<CliAccountState>(); pending.push({ platform, result }); return result.promise;
    } },
  }, { window: { addEventListener: (name: string, callback: () => void) => listeners.set(name, callback), removeEventListener: (name: string) => listeners.delete(name) } });
  h.render(() => h.exports.useCliAccountsOverview());
  assert.deepEqual(pending.map(item => item.platform), [...CLI_PLATFORM_IDS]);
  pending.splice(0).forEach(({ result }) => result.resolve(state('initial')));
  await settlePromises();
  assert.equal(h.flush().gemini.currentAccountId, 'initial');

  listeners.get('focus')!();
  const stale = pending.splice(0);
  listeners.get('cli-accounts-changed')!();
  pending.splice(0).forEach(({ platform, result }) => platform === 'gemini' ? result.reject(new Error('temporarily unavailable')) : result.resolve(state('latest')));
  await settlePromises();
  assert.equal(h.flush().gemini.currentAccountId, 'initial');
  assert.equal(h.flush().pi.currentAccountId, 'latest');
  stale.forEach(({ result }) => result.resolve(state('stale')));
  await settlePromises();
  assert.equal(h.flush().pi.currentAccountId, 'latest');
  h.unmount();
  assert.equal(listeners.size, 0);
});
