import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { computeReorderedAccountIds } from './antigravityAccountReorder';

describe('computeReorderedAccountIds', () => {
  it('moves an account upward while preserving the order of all other accounts', () => {
    const accounts = [{ id: 'a' }, { id: 'b' }, { id: 'c' }, { id: 'd' }];
    assert.deepEqual(computeReorderedAccountIds(accounts, 'c', 'a'), ['c', 'a', 'b', 'd']);
  });

  it('moves an account downward across filtered or paginated gaps without dropping hidden items', () => {
    const accounts = [{ id: 'a' }, { id: 'hidden-free' }, { id: 'b' }, { id: 'c' }];
    assert.deepEqual(computeReorderedAccountIds(accounts, 'a', 'c'), [
      'hidden-free',
      'b',
      'c',
      'a',
    ]);
  });

  it('returns null when active and over ids are identical or missing', () => {
    const accounts = [{ id: 'a' }, { id: 'b' }];
    assert.equal(computeReorderedAccountIds(accounts, 'a', 'a'), null);
    assert.equal(computeReorderedAccountIds(accounts, 'missing', 'b'), null);
    assert.equal(computeReorderedAccountIds(accounts, 'a', 'missing'), null);
    assert.equal(computeReorderedAccountIds(accounts, '', 'b'), null);
  });

  it('deduplicates repeated ids before moving', () => {
    const accounts = [{ id: 'a' }, { id: 'b' }, { id: 'a' }, { id: 'c' }];
    assert.deepEqual(computeReorderedAccountIds(accounts, 'c', 'b'), ['a', 'c', 'b']);
  });
});
