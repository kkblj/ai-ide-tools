import assert from 'node:assert/strict';
import test from 'node:test';
import { deferred, loadHookModule, settlePromises } from '../../../../tests/helpers/reactHookHarness';
import { PELICAN_BENCHMARKS } from './pelicanBenchmarks.ts';
import { clearPelicanModelCacheForTests } from './pelicanModelCache.ts';
import type { PelicanModelOption } from '../../../types/codexPelican.ts';

function nodes(tree: any): any[] {
  if (Array.isArray(tree)) return tree.flatMap(nodes);
  return tree && typeof tree === 'object' ? [tree, ...nodes(tree.props?.children)] : [];
}

const t = (key: string) => key;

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
}

function createPlatformSetupHarness(options: {
  accounts?: any[];
  listModels: (platform: string, accountId?: string, forceRefresh?: boolean) => Promise<PelicanModelOption[]>;
  initialModel?: string;
}) {
  const state = {
    sourceMode: 'accounts',
    providerTargets: [],
    customEndpoint: { label: '', baseUrl: '', apiKey: '', wireApi: 'chat_completions', authScheme: 'bearer' },
    selectedAccountIds: [],
    starting: false,
    draft: {
      model: options.initialModel ?? 'auto',
      prompt: PELICAN_BENCHMARKS.animation as string,
      effort: 'medium',
      concurrency: 1,
    },
    setSourceMode() {},
    updateCustomEndpoint() {},
    updateDraft(patch: any) {
      Object.assign(state.draft, patch);
    },
    async start() {},
  };
  const pelicanStore = Object.assign((select: any) => select(state), { getState: () => state });
  const emptyStore = (accounts: any[] = []) =>
    Object.assign((select: any) => select({ accounts }), {
      getState: () => ({ fetchAccounts: async () => {} }),
    });

  const h = loadHookModule(new URL('./PelicanPlatformSetup.tsx', import.meta.url), {
    'react-i18next': { useTranslation: () => ({ t }) },
    'lucide-react': { Info: 'info-icon', RefreshCw: 'refresh-icon' },
    '../../../stores/useCodexPelicanStore': { useCodexPelicanStore: pelicanStore },
    '../../../stores/useAccountStore': { useAccountStore: emptyStore() },
    '../../../stores/useClaudeAccountStore': { useClaudeAccountStore: emptyStore() },
    '../../../stores/useGrokAccountStore': { useGrokAccountStore: emptyStore() },
    '../../../stores/useZcodeAccountStore': { useZcodeAccountStore: emptyStore() },
    '../../../stores/useWorkbuddyAccountStore': { useWorkbuddyAccountStore: emptyStore(options.accounts ?? []) },
    '../../../stores/useCodebuddyCnAccountStore': { useCodebuddyCnAccountStore: emptyStore() },
    '../../../stores/useCodebuddyAccountStore': { useCodebuddyAccountStore: emptyStore() },
    '../../../stores/useWorkbuddyAiAccountStore': { useWorkbuddyAiAccountStore: emptyStore() },
    '../../../stores/useGitHubCopilotAccountStore': { useGitHubCopilotAccountStore: emptyStore() },
    '../../../stores/useDeepSeekAccountStore': { useDeepSeekAccountStore: emptyStore() },
    '../../../stores/useKiroAccountStore': { useKiroAccountStore: emptyStore() },
    '../../../stores/useZedAccountStore': { useZedAccountStore: emptyStore() },
    '../../../stores/useMinimaxCodeAccountStore': { useMinimaxCodeAccountStore: emptyStore() },
    '../../../services/cliAccountService': { listAccounts: async () => ({ accounts: [] }) },
    '../../../services/codexPelicanService': { listPelicanPlatformModels: options.listModels },
    '../../../services/t3codeService': { getT3codeProviderWorkspace: async () => null },
    '../../SingleSelectDropdown': { SingleSelectDropdown: 'dropdown' },
    '../../ModalErrorMessage': {
      ModalErrorMessage: 'error',
      useModalErrorState: () => ({ clear() {}, set() {}, message: null, scrollKey: 0 }),
    },
    './PelicanProviderSetup': { PelicanProviderSetup: 'provider-setup' },
    './PelicanReference': { PelicanReference: 'reference' },
  });

  return { h, state };
}

test.beforeEach(() => {
  installMockStorage();
  clearPelicanModelCacheForTests();
});

test('model dropdown renders immediately before remote fetch finishes and never overwrites manual edits', async () => {
  const pending = deferred<PelicanModelOption[]>();
  const calls: Array<{ platform: string; accountId?: string; forceRefresh?: boolean }> = [];
  const { h, state } = createPlatformSetupHarness({
    accounts: [{ id: 'wb-1', email: 'a@example.com', nickname: 'Alice', plan_type: 'FREE' }],
    listModels: (platform, accountId, forceRefresh) => {
      calls.push({ platform, accountId, forceRefresh });
      return pending.promise;
    },
  });

  h.render(() => h.exports.PelicanPlatformSetup({ platform: 'workbuddy', mask: (v: string) => v }));

  // Frame 0 (while remote fetch is still pending): model dropdown is ALREADY visible with instant defaults.
  const modelDropdown = () =>
    nodes(h.flush()).find((node) => node.type === 'dropdown' && node.props.ariaLabel === 'pelican.model');
  assert.ok(modelDropdown(), 'model dropdown must render immediately while remote fetch is pending');
  assert.ok(modelDropdown().props.options.some((opt: any) => opt.value === 'auto'));
  assert.equal(calls.length, 1);

  // User manually types a custom model while remote fetch is still in flight.
  const modelInput = nodes(h.flush()).find((node) => node.type === 'input' && node.props['data-field'] === 'model');
  modelInput.props.onChange({ target: { value: 'custom-user-model' } });
  assert.equal(state.draft.model, 'custom-user-model');

  // Remote cloud catalog arrives with >6 models including duplicate labels.
  pending.resolve([
    { id: 'auto', label: 'Auto', recommended: true },
    { id: 'hy4', label: 'Hy4' },
    { id: 'hy4-flash', label: 'Hy4 flash' },
    { id: 'hy4-flash-free', label: 'Hy4 flash' },
    { id: 'minimax-m4', label: 'MiniMax-M4' },
    { id: 'deepseek-v4.1-flash', label: 'DeepSeek-V4.1-Flash' },
    { id: 'glm-5.4', label: 'GLM-5.4' },
  ]);
  await settlePromises();

  const updated = modelDropdown();
  assert.equal(updated.props.options.length, 7);
  assert.equal(updated.props.options[2].label, 'Hy4 flash (hy4-flash)');
  assert.equal(updated.props.options[3].label, 'Hy4 flash (hy4-flash-free)');
  assert.ok(updated.props.search, 'search should be enabled for >6 model options');
  // Manual user input must NOT be clobbered by async model arrival.
  assert.equal(state.draft.model, 'custom-user-model');

  // Clicking manual refresh triggers forceRefresh=true.
  const refreshBtn = nodes(h.flush()).find(
    (node) => node.type === 'button' && node.props.className?.includes('pelican-model-refresh-btn'),
  );
  assert.ok(refreshBtn);
  refreshBtn.props.onClick();
  await settlePromises();
  assert.equal(calls.length, 2);
  assert.equal(calls[1].forceRefresh, true);

  h.unmount();
});

test('model dropdown remains visible and usable even when remote model fetch fails', async () => {
  const { h } = createPlatformSetupHarness({
    accounts: [{ id: 'wb-1', email: 'a@example.com', plan_type: 'FREE' }],
    listModels: async () => {
      throw new Error('network error');
    },
  });

  h.render(() => h.exports.PelicanPlatformSetup({ platform: 'workbuddy', mask: (v: string) => v }));
  await settlePromises();

  const dropdown = nodes(h.flush()).find(
    (node) => node.type === 'dropdown' && node.props.ariaLabel === 'pelican.model',
  );
  assert.ok(dropdown, 'model dropdown must remain visible after fetch error');
  assert.ok(dropdown.props.options.length > 0);
  h.unmount();
});
