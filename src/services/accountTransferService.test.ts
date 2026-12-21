import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
import { loadHookModule } from '../../tests/helpers/reactHookHarness';
import { ALL_PLATFORM_IDS } from '../types/platform';
import { CLI_PLATFORM_IDS, type CliPlatformId } from '../types/cliAccounts';

function harness(empty = false, failedPlatform?: CliPlatformId) {
  const file = new URL('./accountTransferService.ts', import.meta.url);
  const source = ts.createSourceFile('service.ts', readFileSync(file, 'utf8'), ts.ScriptTarget.ES2022);
  const imports: Record<string, unknown> = {};
  const emptyService = new Proxy({}, { get: () => async () => [] });
  for (const statement of source.statements) {
    if (ts.isImportDeclaration(statement) && ts.isStringLiteral(statement.moduleSpecifier)) imports[statement.moduleSpecifier.text] = emptyService;
  }
  const exported: Array<{ platform: CliPlatformId; ids: string[] }> = [];
  const imported: Array<{ platform: CliPlatformId; content: unknown }> = [];
  const backup = (platform: CliPlatformId) => ({ schema: 'cockpit.cli-accounts', version: 1, platform, accounts: [
    { name: 'personal', files: { 'auth.json': 'cGVyc29uYWw=' } },
    { name: 'work', files: { 'auth.json': 'd29yaw==' } },
  ] });
  imports['../types/platform'] = { ALL_PLATFORM_IDS };
  imports['../types/cliAccounts'] = { CLI_PLATFORM_IDS };
  imports['./cliAccountService'] = {
    listAccounts: async (platform: CliPlatformId) => ({ accounts: empty ? [] : [{ id: `${platform}-1` }, { id: `${platform}-2` }] }),
    exportAccounts: async (platform: CliPlatformId, ids: string[]) => {
      exported.push({ platform, ids: [...ids] });
      return JSON.stringify(backup(platform));
    },
    importFromJson: async (platform: CliPlatformId, content: string) => {
      imported.push({ platform, content: JSON.parse(content) });
      if (platform === failedPlatform) throw new Error('credential import failed');
      return [{ id: 'new-personal' }, { id: 'new-work' }];
    },
  };
  return { service: loadHookModule(file, imports).exports, exported, imported, backup };
}

test('unified backup round-trips both independent accounts for all seven CLI platforms', async () => {
  const h = harness();
  const bundle = await h.service.buildAccountTransferBundle();
  assert.equal(bundle.summary.account_count, 14);
  assert.equal(h.exported.length, 7);
  for (const platform of CLI_PLATFORM_IDS) {
    assert.deepEqual(h.exported.find(item => item.platform === platform)?.ids, [`${platform}-1`, `${platform}-2`]);
    assert.equal(bundle.platforms[platform].account_count, 2);
    assert.deepEqual(JSON.parse(JSON.stringify(bundle.platforms[platform].exported_data)), h.backup(platform));
  }
  const result = await h.service.importAllAccountsFromTransferJson(JSON.stringify(bundle));
  assert.equal(result.imported_count, 14);
  assert.equal(result.platform_success_count, 7);
  assert.equal(result.platform_failed_count, 0);
  const expectedCliOrder = ALL_PLATFORM_IDS.filter((platform): platform is CliPlatformId =>
    (CLI_PLATFORM_IDS as readonly string[]).includes(platform),
  );
  assert.deepEqual(h.imported, expectedCliOrder.map(platform => ({ platform, content: h.backup(platform) })));
});

test('empty CLI platforms do not export credentials or invoke importers', async () => {
  const h = harness(true);
  const bundle = await h.service.buildAccountTransferBundle();
  assert.equal(bundle.summary.account_count, 0);
  assert.equal(h.exported.length, 0);
  const result = await h.service.importAllAccountsFromTransferJson(JSON.stringify(bundle));
  assert.equal(result.imported_count, 0);
  assert.equal(h.imported.length, 0);
});

test('one CLI import failure is reported without losing other platform progress', async () => {
  const h = harness(false, 'openclaw');
  const snapshots: Array<{ completed_platforms: number; imported_accounts: number }> = [];
  const result = await h.service.importAllAccountsFromTransferJson(JSON.stringify(await h.service.buildAccountTransferBundle()), {
    onProgress: (snapshot: { completed_platforms: number; imported_accounts: number }) => snapshots.push(snapshot),
  });
  assert.equal(result.imported_count, 12);
  assert.equal(result.platform_failed_count, 1);
  assert.equal(h.imported.length, 7);
  assert.equal(result.details.find((item: { platform: string }) => item.platform === 'openclaw').error, 'credential import failed');
  assert.equal(snapshots[snapshots.length - 1]?.completed_platforms, ALL_PLATFORM_IDS.length);
  assert.equal(snapshots[snapshots.length - 1]?.imported_accounts, 12);
});
