import assert from 'node:assert/strict';
import test from 'node:test';
import { loadHookModule } from '../../tests/helpers/reactHookHarness';

function nodes(value: any): any[] {
  if (!value || typeof value !== 'object') return [];
  if (Array.isArray(value)) return value.flatMap(nodes);
  return [value, ...nodes(value.props?.children)];
}

function renderPreview(
  jsonContent: string,
  hidden = true,
  maskPreviewContent?: (content: string) => string,
) {
  const h = loadHookModule(new URL('./ExportJsonModal.tsx', import.meta.url), {
    'react-i18next': {
      useTranslation: () => ({
        t: (key: string, fallback?: string) => fallback ?? key,
      }),
    },
    '../hooks/useEscClose': { useEscCloseTopmost() {} },
    '../hooks/useModalFocusTrap': { useModalFocusTrap() {} },
  });
  h.render(() => h.exports.ExportJsonPreview({ jsonContent, hidden, maskPreviewContent }));
  return h;
}

test('large export content renders a truncated preview immediately', () => {
  const items = Array.from({ length: 20000 }, (_, index) => ({ id: index, value: index * 1.5, name: `item-${index}` }));
  const h = renderPreview(JSON.stringify({ items }));
  const tree = h.flush();

  const textarea = nodes(tree).find((node) => node.type === 'textarea');
  assert.ok(textarea);
  assert.ok(String(textarea.props.value).length <= 300 * 1024);
  assert.match(String(textarea.props.value), /\*\*\*/);

  const note = nodes(tree).find((node) => String(node.props?.className ?? '').includes('export-json-preview-note'));
  assert.ok(note);
  assert.equal(note.props.children, 'common.previewTruncated');
  assert.equal(textarea.props['aria-describedby'], note.props.id);
  h.unmount();
});

test('revealed export preview truncates without splitting an emoji', () => {
  const start = '{"value":"';
  const prefix = start + 'a'.repeat(300 * 1024 - start.length - 1);
  const h = renderPreview(prefix + '🧪 more content"}', false);
  const tree = h.flush();
  const textarea = nodes(tree).find((node) => node.type === 'textarea');
  assert.ok(textarea);
  assert.equal(textarea.props.value.length, prefix.length);
  assert.ok(textarea.props.value === prefix);
  h.unmount();
});

test('small export content keeps rendering the preview immediately', () => {
  const h = renderPreview('{"email":"user@example.com"}');
  const tree = h.flush();

  const textarea = nodes(tree).find((node) => node.type === 'textarea');
  assert.ok(textarea);
  assert.match(String(textarea.props.value), /"email": "us\*\*\*om"/);
  assert.ok(!nodes(tree).some((node) => String(node.props?.className ?? '').includes('export-json-preview-note')));
  h.unmount();
});

test('copying and saving a large export send the complete JSON', async () => {
  const json = JSON.stringify({ accounts: 'a'.repeat(400 * 1024), tail: 'complete' });
  let copied = '';
  let saved = '';
  const h = loadHookModule(new URL('../hooks/useExportJsonModal.ts', import.meta.url), {
    '@tauri-apps/plugin-dialog': { save: async () => '/fixture/export.json' },
    '@tauri-apps/plugin-opener': {},
    '@tauri-apps/api/core': {
      invoke: async (command: string, args?: { content: string }) => {
        if (command === 'get_downloads_dir') return '/fixture';
        assert.equal(command, 'save_text_file');
        saved = args!.content;
      },
    },
    '../utils/windowsOperationDialog': { presentWindowsOperationError: () => false },
  }, {
    navigator: {
      userAgent: 'fixture',
      clipboard: { writeText: async (content: string) => { copied = content; } },
    },
    window: { setTimeout: () => undefined },
  });
  const options = { exportFilePrefix: 'test', exportJsonByIds: async () => json };
  const modal = h.render(() => h.exports.useExportJsonModal(options));
  await modal.startExport(['fixture']);
  const opened = h.flush();
  await opened.copyJson();
  await opened.saveJson();

  assert.ok(copied === json);
  assert.ok(saved === json);
  h.unmount();
});

test('custom preview masker masks plain-text RT lines while hidden and reveals full lines when unhidden', () => {
  const rtText = '1//0gTokenFirst_11\n1//0gTokenSecond_22';
  const masker = (text: string) =>
    text
      .split('\n')
      .map((line) => `1//***${line.slice(-2)}`)
      .join('\n');

  const hiddenHarness = renderPreview(rtText, true, masker);
  const hiddenTextarea = nodes(hiddenHarness.flush()).find((node) => node.type === 'textarea');
  assert.equal(hiddenTextarea.props.value, '1//***11\n1//***22');
  hiddenHarness.unmount();

  const revealedHarness = renderPreview(rtText, false, masker);
  const revealedTextarea = nodes(revealedHarness.flush()).find((node) => node.type === 'textarea');
  assert.equal(revealedTextarea.props.value, rtText);
  revealedHarness.unmount();
});

test('ExportJsonModal disables preview, copy, and download buttons when content is empty', () => {
  const h = loadHookModule(new URL('./ExportJsonModal.tsx', import.meta.url), {
    'react-i18next': {
      useTranslation: () => ({
        t: (key: string, fallback?: string) => fallback ?? key,
      }),
    },
    '../hooks/useEscClose': { useEscCloseTopmost() {} },
    '../hooks/useModalFocusTrap': { useModalFocusTrap() {} },
  });
  h.render(() =>
    h.exports.ExportJsonModal({
      isOpen: true,
      title: 'Export RT',
      jsonContent: '',
      hidden: true,
      copied: false,
      saving: false,
      savedPath: null,
      canOpenSavedDirectory: false,
      pathCopied: false,
      onClose() {},
      onToggleHidden() {},
      onCopyJson: async () => {},
      onSaveJson: async () => {},
      onOpenSavedDirectory: async () => {},
      onCopySavedPath: async () => {},
    }),
  );
  const tree = h.flush();
  const actionContainer = nodes(tree).find((node) => node.props?.className === 'export-json-actions');
  const actionButtons = nodes(actionContainer).filter((node) => node.type === 'button');
  assert.equal(actionButtons.length, 3);
  assert.ok(actionButtons.every((button) => button.props.disabled === true));
  h.unmount();
});

test('useExportJsonModal supports switching file options to .txt for RT export and back to .json', async () => {
  const saveCalls: Array<{ defaultPath: string; filters: Array<{ name: string; extensions: string[] }> }> = [];
  const savedContents: string[] = [];
  let copied = '';
  const h = loadHookModule(new URL('../hooks/useExportJsonModal.ts', import.meta.url), {
    '@tauri-apps/plugin-dialog': {
      save: async (opts: { defaultPath: string; filters: Array<{ name: string; extensions: string[] }> }) => {
        saveCalls.push(opts);
        return `/fixture/${opts.defaultPath}`;
      },
    },
    '@tauri-apps/plugin-opener': {},
    '@tauri-apps/api/core': {
      invoke: async (command: string, args?: { content: string }) => {
        if (command === 'get_downloads_dir') return '/fixture';
        assert.equal(command, 'save_text_file');
        savedContents.push(args!.content);
      },
    },
    '../utils/windowsOperationDialog': { presentWindowsOperationError: () => false },
  }, {
    navigator: {
      userAgent: 'fixture',
      clipboard: { writeText: async (content: string) => { copied = content; } },
    },
    window: { setTimeout: () => undefined },
  });

  const options = {
    exportFilePrefix: 'accounts_export',
    exportJsonByIds: async () => '[{"email":"a@b.com","refresh_token":"1//0gToken_AA"}]',
  };
  const modal = h.render(() => h.exports.useExportJsonModal(options));
  await modal.startExport(['acc-1'], 'alice');

  let state = h.flush();
  state.replaceJsonContent('1//0gToken_AA', {
    fileNameSuffix: '_rt',
    extension: 'txt',
    filterName: 'Text',
  });
  state = h.flush();
  await state.copyJson();
  await state.saveJson();

  assert.equal(copied, '1//0gToken_AA');
  assert.equal(savedContents[0], '1//0gToken_AA');
  assert.match(saveCalls[0].defaultPath, /^alice_rt_\d{4}-\d{2}-\d{2}\.txt$/);
  assert.deepEqual(JSON.parse(JSON.stringify(saveCalls[0].filters)), [
    { name: 'Text', extensions: ['txt'] },
  ]);

  state = h.flush();
  state.replaceJsonContent('[{"email":"a@b.com","refresh_token":"1//0gToken_AA"}]', {
    fileNameSuffix: '',
    extension: 'json',
    filterName: 'JSON',
  });
  state = h.flush();
  await state.saveJson();

  assert.match(saveCalls[1].defaultPath, /^alice_\d{4}-\d{2}-\d{2}\.json$/);
  assert.deepEqual(JSON.parse(JSON.stringify(saveCalls[1].filters)), [
    { name: 'JSON', extensions: ['json'] },
  ]);
  h.unmount();
});
