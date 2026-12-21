import assert from 'node:assert/strict';
import test from 'node:test';
import { loadHookModule } from '../../../tests/helpers/reactHookHarness.ts';

function nodes(value: any): any[] {
  if (!value || typeof value !== 'object') return [];
  if (Array.isArray(value)) return value.flatMap(nodes);
  return [value, ...nodes(value.props?.children)];
}

test('AntigravityAccountActionMenu opens portal menu and dispatches actions cleanly', () => {
  const calls: string[] = [];
  const docListeners = new Map<string, Set<Function>>();
  const winListeners = new Map<string, Set<Function>>();
  const fakeDoc = {
    body: { nodeName: 'BODY' },
    addEventListener(type: string, fn: Function) {
      if (!docListeners.has(type)) docListeners.set(type, new Set());
      docListeners.get(type)!.add(fn);
    },
    removeEventListener(type: string, fn: Function) {
      docListeners.get(type)?.delete(fn);
    },
  };
  const fakeWin = {
    innerWidth: 1280,
    innerHeight: 800,
    addEventListener(type: string, fn: Function) {
      if (!winListeners.has(type)) winListeners.set(type, new Set());
      winListeners.get(type)!.add(fn);
    },
    removeEventListener(type: string, fn: Function) {
      winListeners.get(type)?.delete(fn);
    },
  };

  const mod = loadHookModule(
    new URL('./AntigravityAccountActionMenu.tsx', import.meta.url),
    {
      'react-dom': { createPortal: (node: unknown) => node },
    },
    { document: fakeDoc, window: fakeWin },
  );

  const props = {
    t: ((key: string, fallback?: string) => fallback || key) as any,
    hasNote: true,
    hasError: true,
    isPendingOAuth: false,
    onViewDetails: () => calls.push('details'),
    onViewError: () => calls.push('error'),
    onOpenNote: () => calls.push('note'),
    onEditTags: () => calls.push('tags'),
    onExport: () => calls.push('export'),
    onDelete: () => calls.push('delete'),
  };

  let tree = nodes(mod.render(() => mod.exports.AntigravityAccountActionMenu(props)));
  const trigger = tree.find((n) => n.type === 'button' && n.props['aria-haspopup'] === 'menu');
  assert.ok(trigger, 'renders menu trigger button');
  assert.equal(trigger.props['aria-expanded'], false);
  trigger.props.ref.current = {
    getBoundingClientRect: () => ({ top: 120, bottom: 147, right: 1100, left: 1030 }),
    contains: () => false,
  };

  trigger.props.onClick({ stopPropagation() {} });
  tree = nodes(mod.flush());
  const menuItems = tree.filter((n) => n.type === 'button' && n.props.role === 'menuitem');
  assert.equal(menuItems.length, 6, 'renders error, details, note, tags, export, delete menu items');

  menuItems[1].props.onClick();
  tree = nodes(mod.flush());
  assert.deepEqual(calls, ['details']);
  assert.equal(tree.filter((n) => n.props?.role === 'menuitem').length, 0, 'closes menu after action');
  mod.unmount();
});
