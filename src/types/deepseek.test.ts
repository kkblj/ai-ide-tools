import assert from 'node:assert/strict';
import test from 'node:test';
import {
  extractDeepSeekTokensFromInput,
  formatDeepSeekWallet,
  formatDeepSeekWalletsSummary,
  getDeepSeekAccountDisplayEmail,
  getDeepSeekPlanBadge,
  getDeepSeekPrimaryBalanceAmount,
  getDeepSeekStatusTone,
  type DeepSeekAccount,
} from './deepseek';

function sampleAccount(overrides: Partial<DeepSeekAccount> = {}): DeepSeekAccount {
  return {
    id: 'deepseek_oauth_1',
    email: 'dev@deepseek.com',
    auth_mode: 'oauth',
    access_token: 'tok-1234567890',
    wallets: [{ currency: 'CNY', balance: '25.5' }],
    bonus_wallets: [{ currency: 'CNY', balance: '5.00' }],
    is_available: true,
    status: 'normal',
    created_at: 1_700_000_000,
    last_used: 1_700_000_000,
    ...overrides,
  };
}

test('formats DeepSeek CNY and USD wallets consistently', () => {
  assert.equal(formatDeepSeekWallet({ currency: 'CNY', balance: '12.5' }), '¥12.50');
  assert.equal(formatDeepSeekWallet({ currency: 'USD', balance: '3' }), '$3.00');
  assert.equal(
    formatDeepSeekWalletsSummary([
      { currency: 'CNY', balance: '12.5' },
      { currency: 'USD', balance: '2' },
    ]),
    '¥12.50 · $2.00',
  );
});

test('computes DeepSeek display metadata, plan badges, status tone, and balance sort score', () => {
  const oauth = sampleAccount({ nickname: 'Alice', contact: '138****8888' });
  assert.equal(getDeepSeekAccountDisplayEmail(oauth), 'Alice');
  assert.equal(getDeepSeekPlanBadge(oauth), 'OAuth');
  assert.equal(getDeepSeekStatusTone(oauth), 'normal');
  assert.equal(getDeepSeekPrimaryBalanceAmount(oauth), 30.5);

  const apiKey = sampleAccount({
    auth_mode: 'api_key',
    status: 'insufficient',
    is_available: false,
    wallets: [{ currency: 'USD', balance: '10' }],
    bonus_wallets: [],
  });
  assert.equal(getDeepSeekPlanBadge(apiKey), 'API Key');
  assert.equal(getDeepSeekStatusTone(apiKey), 'warning');
  assert.equal(getDeepSeekPrimaryBalanceAmount(apiKey), 72);
});

test('extracts single, multi-line, delimited, and JSON DeepSeek tokens without duplicates', () => {
  const multi = [
    '# comment line',
    'sk-deepseek-alpha-1111111111',
    'ProdKey----sk-deepseek-beta-2222222222',
    'sk-deepseek-alpha-1111111111',
  ].join('\n');
  assert.deepEqual(extractDeepSeekTokensFromInput(multi), [
    'sk-deepseek-alpha-1111111111',
    'sk-deepseek-beta-2222222222',
  ]);

  const jsonInput = JSON.stringify([
    { api_key: 'sk-json-one-123456' },
    { token: 'dsh-oauth-token-789012' },
  ]);
  assert.deepEqual(extractDeepSeekTokensFromInput(jsonInput), [
    'sk-json-one-123456',
    'dsh-oauth-token-789012',
  ]);
});
