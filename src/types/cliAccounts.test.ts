import assert from 'node:assert/strict';
import test from 'node:test';
import { CLI_PLATFORM_IDS, CLI_PLATFORMS, isCliPlatform } from './cliAccounts';
import { ALL_PLATFORM_IDS, PLATFORM_PAGE_MAP, isAccountPlatform } from './platform';
import { isMainWindowNavigablePage } from './navigation';

test('every additional CC Switch app is an account platform with a restorable page', () => {
  assert.equal(new Set(ALL_PLATFORM_IDS).size, ALL_PLATFORM_IDS.length);
  for (const id of CLI_PLATFORM_IDS) {
    assert.ok(ALL_PLATFORM_IDS.includes(id));
    assert.ok(isAccountPlatform(id));
    assert.equal(PLATFORM_PAGE_MAP[id], id);
    assert.ok(isMainWindowNavigablePage(id));
    assert.ok(CLI_PLATFORMS[id].loginHint.length > 0);
  }
});

test('existing platforms and arbitrary input are never routed to the additional CLI manager', () => {
  for (const value of ['codex', 'claude', 'deepseek', 'antigravity', '../pi', 'gemini;command', '']) assert.equal(isCliPlatform(value), false);
  assert.equal(isCliPlatform('kimi'), true);
});
