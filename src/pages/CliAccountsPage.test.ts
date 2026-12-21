import assert from 'node:assert/strict';
import test from 'node:test';
import { loadHookModule, settlePromises } from '../../tests/helpers/reactHookHarness';
import { CLI_PLATFORMS, type CliAccount, type CliPlatformId } from '../types/cliAccounts';

function nodes(value: any): any[] {
  if (!value || typeof value !== 'object') return [];
  if (Array.isArray(value)) return value.flatMap(nodes);
  return [value, ...nodes(value.props?.children)];
}
function label(value: any): string {
  if (value == null || typeof value === 'boolean') return '';
  if (Array.isArray(value)) return value.map(label).join('');
  return typeof value === 'object' ? label(value.props?.children) : String(value);
}

function harness(platform: CliPlatformId = 'gemini') {
  const accounts: CliAccount[] = [];
  const events: string[] = [];
  const calls: string[] = [];
  let failReload = false;
  const addAccount = (name: string) => {
    const account: CliAccount = { id: `id-${accounts.length}`, platform, name, source: 'login', createdAt: 1, lastUsed: null, profileDir: '/fixture/profile', credentialStatus: 'pending' };
    accounts.push(account);
    return account;
  };
  const service = {
    listAccounts: async () => {
      calls.push('list');
      if (failReload) throw new Error('refresh failed');
      return { accounts: [...accounts], currentAccountId: null, executable: '/fixture/client', configuredExecutable: '' };
    },
    createAccount: async (_platform: string, name: string) => addAccount(name),
    launchAccount: async () => { throw new Error('terminal failed'); },
    importCcSwitch: async () => { addAccount('partially imported'); throw new Error('remaining import failed'); },
  };
  const h = loadHookModule(new URL('./CliAccountsPage.tsx', import.meta.url), {
    '../types/cliAccounts': { CLI_PLATFORMS },
    '../services/cliAccountService': service,
    '../utils/platformMeta': { renderPlatformIcon: () => null },
    '@tauri-apps/plugin-dialog': {},
    '@tauri-apps/plugin-fs': {},
    '@tauri-apps/api/core': {},
  }, {
    window: { addEventListener() {}, removeEventListener() {}, dispatchEvent: (event: { type: string }) => events.push(event.type) },
    CustomEvent: class { constructor(readonly type: string) {} },
  });
  h.render(() => h.exports.CliAccountsPage({ platform }));
  return {
    h, accounts, events, calls, service,
    async ready() { await settlePromises(); return h.flush(); },
    click(text: string) {
      const button = nodes(h.flush()).find(node => node.type === 'button' && label(node) === text);
      assert.ok(button, `button ${text}`);
      const result = button.props.onClick(); h.flush(); return result;
    },
    name(value: string) {
      const input = nodes(h.flush()).find(node => node.type === 'input' && node.props.placeholder === '例如：个人账号、工作账号');
      assert.ok(input); input.props.onChange({ target: { value } }); h.flush();
    },
    submit() { nodes(h.flush()).find(node => node.type === 'form').props.onSubmit({ preventDefault() {} }); },
    failReload() { failReload = true; },
    text() { return label(h.flush()); },
  };
}

test('a saved login account stays visible when opening the terminal fails', async () => {
  const h = harness(); await h.ready();
  h.click('登录新账号'); h.name('work'); h.submit(); await h.ready();
  assert.equal(h.accounts.length, 1);
  assert.match(h.text(), /多账号管理 · 1 个账号/);
  assert.match(h.text(), /terminal failed/);
  assert.ok(nodes(h.h.flush()).some(node => node.type === 'h2' && label(node) === 'work'));
  assert.deepEqual(h.events, ['cli-accounts-changed']);
  h.h.unmount();
});

test('a partially completed CC Switch import refreshes saved accounts while preserving the error dialog', async () => {
  const h = harness(); await h.ready();
  h.click('从 CC Switch 导入'); h.submit(); await h.ready();
  assert.match(h.text(), /多账号管理 · 1 个账号/);
  assert.match(h.text(), /remaining import failed/);
  assert.ok(nodes(h.h.flush()).some(node => node.type === 'form'));
  assert.deepEqual(h.events, ['cli-accounts-changed']);
  h.h.unmount();
});

test('a secondary refresh failure does not replace the original operation error', async () => {
  const h = harness(); await h.ready();
  h.click('登录新账号'); h.name('work'); h.failReload(); h.submit(); await h.ready();
  assert.match(h.text(), /terminal failed/);
  assert.doesNotMatch(h.text(), /refresh failed/);
  h.h.unmount();
});

test('refreshing login status queries the native store once', async () => {
  const h = harness(); await h.ready(); h.calls.length = 0;
  await h.click('刷新登录状态'); await h.ready();
  assert.deepEqual(h.calls, ['list']);
  h.h.unmount();
});

test('API protocol choices match the native adapters', async () => {
  for (const platform of ['gemini', 'hermes', 'pi', 'omp', 'kimi'] as const) {
    const h = harness(platform); await h.ready(); h.click('API Key');
    const select = nodes(h.h.flush()).find(node => node.type === 'select');
    assert.equal(select.props.value, CLI_PLATFORMS[platform].api);
    assert.equal(select.props.disabled, platform === 'gemini' || platform === 'hermes');
    assert.deepEqual(Array.from(nodes(select.props.children).filter(node => node.type === 'option'), node => node.props.value), platform === 'kimi' ? ['openai', 'anthropic', 'gemini', 'kimi'] : ['openai', 'anthropic', 'gemini']);
    h.h.unmount();
  }
});
