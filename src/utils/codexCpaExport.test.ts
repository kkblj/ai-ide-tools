import assert from 'node:assert/strict';
import test from 'node:test';
import { buildCodexExportContent } from './codexExportFormats.ts';
import { defaultCodexPelicanConcurrency, parsePelicanConcurrency } from '../components/codex/pelican/pelicanSetupModel.ts';

const account = {
  id: 'fixture', email: 'a+b@example.org', account_id: 'org', plan_type: 'plus',
  tokens: { access_token: 'access', refresh_token: 'refresh', id_token: 'id' },
};

test('CPA exports flat OAuth fields and preserves original filenames, including duplicate emails', () => {
  const single = buildCodexExportContent(JSON.stringify([account]), 'cpa', 'accounts');
  assert.equal(single.type, 'single');
  assert.equal(single.fileNameBase, 'accounts_cpa');
  const result = buildCodexExportContent(JSON.stringify([account, account]), 'cpa', 'accounts');
  assert.equal(result.type, 'multiple');
  assert.deepEqual(result.documents.map(d => d.fileNameBase), [
    'accounts_cpa_01_a+b@example.org_org',
    'accounts_cpa_02_a+b@example.org_org',
  ]);
  const data = JSON.parse(result.documents[0].jsonContent);
  assert.equal(data.email, account.email);
  assert.equal(data.access_token, 'access');
  assert.equal(data.account_id, 'org');
  assert.equal(data.chatgpt_plan_type, 'plus');
  assert.equal(data.plan_type, 'plus');
  assert.equal(data.tokens, undefined);
  assert.throws(() => buildCodexExportContent(JSON.stringify([account, { ...account, tokens: {} }]), 'cpa', 'accounts'));
});

test('official auth export retains nested tokens and distinctive filename', () => {
  const result = buildCodexExportContent(JSON.stringify([account]), 'auth_json', 'accounts');
  assert.equal(result.type, 'single');
  assert.equal(result.fileNameBase, account.email + '.auth');
  assert.equal(JSON.parse(result.jsonContent).tokens.access_token, 'access');
});

test('Codex defaults to three concurrent requests but accepts explicit eight', () => {
  assert.equal(defaultCodexPelicanConcurrency(8), 3);
  assert.equal(defaultCodexPelicanConcurrency(2), 2);
  assert.equal(parsePelicanConcurrency('8'), 8);
});
