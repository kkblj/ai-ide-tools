import assert from 'node:assert/strict';
import test from 'node:test';
import { loadHookModule } from '../../tests/helpers/reactHookHarness';
import * as usageService from '../services/unifiedUsageService';
import { animateLogTableDiff } from '../utils/usageLogAnimation';
import {
  computeLogSpeed,
  formatLogFirstToken,
  formatLogTokensCompact,
  getLogTimingDetails,
} from '../utils/usageLogMetrics';

function collectNodes(tree: any): any[] {
  const nodes: any[] = [];
  function visit(value: any) {
    if (Array.isArray(value)) {
      value.forEach(visit);
      return;
    }
    if (!value || typeof value !== 'object') return;
    nodes.push(value);
    visit(value.props?.children);
  }
  visit(tree);
  return nodes;
}

test('UsageStatsPage matches CC-Switch tab order, status code filter, scope isolation, and removes heatmap', () => {
  const scopeCalls: unknown[][] = [];
  const platformCalls: unknown[] = [];
  const metricCalls: unknown[] = [];
  const statusCalls: unknown[] = [];

  const h = loadHookModule(new URL('./UsageStatsPage.tsx', import.meta.url), {
    'react-i18next': {
      useTranslation: () => ({
        t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
        i18n: { language: 'zh-CN' },
      }),
    },
    '../components/usage/UsageCharts': {
      UsageTrendSvgChart: () => null,
      UsageAnnualHeatmap: () => null,
    },
    '../components/usage/UsageDateRangePicker': {
      UsageDateRangePicker: () => null,
    },
    '../components/usage/UsageHelpTip': {
      UsageHelpTip: (props: any) => ({ type: 'mock-help-tip', props }),
    },
    '../services/unifiedUsageService': usageService,
    '../utils/platformMeta': {
      renderPlatformIcon: (_id: string, size?: number) => ({ type: 'mock-icon', props: { size } }),
    },
    '../stores/useUnifiedUsageStore': {
      useUnifiedUsageStore: () => ({
        preset: '30d',
        customStartTs: null,
        customEndTs: null,
        customLiveEnd: false,
        platform: null,
        accountId: null,
        model: null,
        sourceKind: 'all',
        statusCode: null,
        logsPage: 1,
        logsPageSize: 20,
        activeMetric: 'tokens',
        activeTab: 'logs',
        showTokenBreakdown: false,
        loading: false,
        syncing: false,
        error: null,
        lastSync: null,
        ensureInitialSync: async () => {},
        setPreset: () => {},
        setCustomTimestampRange: () => {},
        setPlatform: (value: unknown) => platformCalls.push(value),
        setScope: (...args: unknown[]) => scopeCalls.push(args),
        setModel: () => {},
        setSourceKind: () => {},
        setStatusCode: (code: unknown) => statusCalls.push(code),
        setLogsPage: () => {},
        setLogsPageSize: () => {},
        setActiveMetric: (metric: unknown) => metricCalls.push(metric),
        setActiveTab: () => {},
        toggleTokenBreakdown: () => {},
        syncAndLoad: async () => {},
        silentSyncAndLoad: async () => {},
        report: {
          availableAccounts: ['codex', 'deepseek'].map((platform) => ({
            platform,
            accountId: 'shared',
            accountLabel: platform,
            isCurrent: false,
            hasTelemetry: true,
          })),
          availablePlatforms: [
            { platform: 'codex', accountCount: 1, hasTelemetry: true },
            { platform: 'deepseek', accountCount: 1, hasTelemetry: false },
          ],
          availableModels: ['gpt-5'],
          byAccount: [],
          byPlatform: [],
          byModel: [],
          trends: [],
          heatmap: [],
          recentLogs: { total: 0, pageSize: 20, items: [] },
        },
      }),
    },
  });

  const initialTree = h.render(() => h.exports.UsageStatsPage());
  const initialNodes = collectNodes(initialTree);

  // Exact tab order: logs -> platforms -> accounts -> models
  const tabs = initialNodes
    .filter((node) => node.type === 'button' && node.props.role === 'tab')
    .map((node) => node.props['data-tab']);
  assert.deepEqual(tabs, ['logs', 'platforms', 'accounts', 'models']);

  // Chart caption renders CC-Switch format: "Tokens · 按天"
  const captionNode = initialNodes.find(
    (node) => node.type === 'div' && node.props?.className === 'usage-cc-chart-caption',
  );
  assert.ok(captionNode);
  const captionText = collectNodes(captionNode)
    .flatMap((n) => (Array.isArray(n.props?.children) ? n.props.children : [n.props?.children]))
    .filter((c) => typeof c === 'string')
    .join('');
  assert.equal(captionText, 'Tokens · 按天');

  // Heatmap card is removed
  assert.equal(
    initialNodes.some((node) => String(node.props?.className || '').includes('usage-heatmap-card')),
    false,
  );

  // Platform icon strip switches platform
  const codexBtn = initialNodes.find(
    (node) => node.type === 'button' && node.props['data-platform'] === 'codex',
  );
  assert.ok(codexBtn);
  codexBtn.props.onClick();
  assert.deepEqual(platformCalls, ['codex']);

  // Hero metric cell switches chart metric
  const hitRateCell = initialNodes.find(
    (node) => node.type === 'button' && node.props['data-metric'] === 'hitRate',
  );
  assert.ok(hitRateCell);
  hitRateCell.props.onClick();
  assert.deepEqual(metricCalls, ['hitRate']);

  // Status code dropdown picks 429 cleanly
  const statusTrigger = initialNodes.find(
    (node) => node.type === 'button' && node.props['data-status-filter-trigger'] === 'true',
  );
  assert.ok(statusTrigger);
  statusTrigger.props.onClick();
  const statusNodes = collectNodes(h.flush());
  const opt429 = statusNodes.find(
    (node) => node.type === 'button' && node.props['data-status-option'] === '429',
  );
  assert.ok(opt429);
  opt429.props.onClick();
  assert.deepEqual(statusCalls, [429]);

  // Open custom Account / Model scope popover and pick deepseek:shared
  const scopeTrigger = collectNodes(h.flush()).find(
    (node) => node.type === 'button' && node.props['aria-label'] === '选择账号',
  );
  assert.ok(scopeTrigger);
  scopeTrigger.props.onClick();
  const openNodes = collectNodes(h.flush());

  const accountButtons = openNodes.filter(
    (node) => node.type === 'button' && typeof node.props['data-account-scope'] === 'string',
  );
  assert.equal(accountButtons.length, 2);
  assert.deepEqual(
    accountButtons.map((btn) => btn.props['data-account-scope']),
    ['codex:shared', 'deepseek:shared'],
  );

  accountButtons[1].props.onClick();
  assert.equal(scopeCalls[0][0], 'deepseek');
  assert.equal(scopeCalls[0][1], 'shared');

  // Top filter bar renders enlarged 22px platform icons
  const toolbarIcons = initialNodes.filter(
    (node) => node.type === 'mock-icon' && node.props?.size === 22,
  );
  assert.equal(toolbarIcons.length, 2);

  h.unmount();
});

test('UsageStatsPage renders 53-week UsageAnnualHeatmap inside overview card when preset is all', () => {
  let heatmapProps: any = null;
  let trendCalls = 0;

  const h = loadHookModule(new URL('./UsageStatsPage.tsx', import.meta.url), {
    'react-i18next': {
      useTranslation: () => ({
        t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
        i18n: { language: 'zh-CN' },
      }),
    },
    '../components/usage/UsageCharts': {
      UsageTrendSvgChart: () => {
        trendCalls += 1;
        return null;
      },
      UsageAnnualHeatmap: (props: any) => {
        heatmapProps = props;
        return { type: 'mock-heatmap', props };
      },
    },
    '../components/usage/UsageDateRangePicker': {
      UsageDateRangePicker: () => null,
    },
    '../components/usage/UsageHelpTip': {
      UsageHelpTip: (props: any) => ({ type: 'mock-help-tip', props }),
    },
    '../services/unifiedUsageService': usageService,
    '../utils/platformMeta': { renderPlatformIcon: () => null },
    '../stores/useUnifiedUsageStore': {
      useUnifiedUsageStore: () => ({
        preset: 'all',
        customStartTs: null,
        customEndTs: null,
        customLiveEnd: false,
        platform: null,
        accountId: null,
        model: null,
        sourceKind: 'all',
        statusCode: null,
        logsPage: 1,
        logsPageSize: 20,
        activeMetric: 'requests',
        activeTab: 'logs',
        showTokenBreakdown: false,
        loading: false,
        syncing: false,
        error: null,
        lastSync: null,
        ensureInitialSync: async () => {},
        setPreset: () => {},
        setCustomTimestampRange: () => {},
        setPlatform: () => {},
        setScope: () => {},
        setModel: () => {},
        setSourceKind: () => {},
        setStatusCode: () => {},
        setLogsPage: () => {},
        setLogsPageSize: () => {},
        setActiveMetric: () => {},
        setActiveTab: () => {},
        toggleTokenBreakdown: () => {},
        syncAndLoad: async () => {},
        silentSyncAndLoad: async () => {},
        report: {
          availableAccounts: [],
          availablePlatforms: [],
          availableModels: [],
          byAccount: [],
          byPlatform: [],
          byModel: [],
          trends: [],
          heatmap: [
            {
              date: '2026-11-27',
              requests: 10,
              freshInputTokens: 100,
              outputTokens: 50,
              cacheCreationTokens: 0,
              cacheReadTokens: 400,
              realTotalTokens: 550,
              cacheableInputTokens: 500,
              cacheHitRate: 0.8,
              costUsd: 0.25,
            },
          ],
          recentLogs: { total: 0, pageSize: 20, items: [] },
        },
      }),
    },
  });

  const tree = h.render(() => h.exports.UsageStatsPage());
  const nodes = collectNodes(tree);
  assert.ok(nodes.some((n) => n.type === h.exports.UsageStatsPage || n.props?.days?.length === 1));
  assert.equal(trendCalls, 0);
  // Render the child heatmap component element to verify props passed through
  const heatmapEl = nodes.find((n) => typeof n.type === 'function' && Array.isArray(n.props?.days));
  assert.ok(heatmapEl);
  heatmapEl.type(heatmapEl.props);
  assert.equal(heatmapProps?.metric, 'requests');
  assert.equal(heatmapProps?.days.length, 1);

  h.unmount();
});

test('CC-Switch style date range picker selects presets and applies custom date-time ranges', () => {
  const presetCalls: string[] = [];
  const customCalls: Array<[number, number | null, boolean]> = [];

  const h = loadHookModule(
    new URL('../components/usage/UsageDateRangePicker.tsx', import.meta.url),
    {
      'react-i18next': {
        useTranslation: () => ({
          t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
          i18n: { language: 'zh-CN' },
        }),
      },
    },
    { setInterval, clearInterval },
  );

  const tree = h.render(() =>
    h.exports.UsageDateRangePicker({
      preset: '7d',
      customStartTs: null,
      customEndTs: null,
      customLiveEnd: false,
      onSelectPreset: (p: string) => presetCalls.push(p),
      onApplyCustomRange: (s: number, e: number | null, live: boolean) =>
        customCalls.push([s, e, live]),
    }),
  );

  const trigger = collectNodes(tree).find(
    (node) => node.type === 'button' && node.props['data-date-range-trigger'] === 'true',
  );
  assert.ok(trigger);

  trigger.props.onClick();
  let openNodes = collectNodes(h.flush());
  const btn30d = openNodes.find(
    (node) => node.type === 'button' && node.props['data-preset'] === '30d',
  );
  assert.ok(btn30d);
  btn30d.props.onClick();
  assert.deepEqual(presetCalls, ['30d']);

  const reopenedTrigger = collectNodes(h.flush()).find(
    (node) => node.type === 'button' && node.props['data-date-range-trigger'] === 'true',
  );
  reopenedTrigger.props.onClick();
  openNodes = collectNodes(h.flush());

  const calDays = openNodes.filter(
    (node) => node.type === 'button' && String(node.props.className || '').includes('usage-range-cal-day'),
  );
  assert.equal(calDays.length, 42);

  const liveCheckbox = openNodes.find(
    (node) => node.type === 'input' && node.props.type === 'checkbox',
  );
  assert.ok(liveCheckbox);
  liveCheckbox.props.onChange({ target: { checked: true } });
  openNodes = collectNodes(h.flush());

  const confirmBtn = openNodes.find(
    (node) => node.type === 'button' && node.props.className === 'usage-range-btn-confirm',
  );
  assert.ok(confirmBtn);
  confirmBtn.props.onClick();
  assert.equal(customCalls.length, 1);
  assert.equal(typeof customCalls[0][0], 'number');
  assert.equal(customCalls[0][1], null);
  assert.equal(customCalls[0][2], true);

  h.unmount();
});

test('UsageDateRangePicker disables calendar days before earliestDate', () => {
  const h = loadHookModule(
    new URL('../components/usage/UsageDateRangePicker.tsx', import.meta.url),
    {
      'react-i18next': {
        useTranslation: () => ({
          t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
          i18n: { language: 'zh-CN' },
        }),
      },
    },
    { setInterval, clearInterval },
  );

  const tree = h.render(() =>
    h.exports.UsageDateRangePicker({
      preset: 'all',
      customStartTs: null,
      customEndTs: null,
      customLiveEnd: false,
      earliestDate: '2026-11-20',
      onSelectPreset: () => {},
      onApplyCustomRange: () => {},
    }),
  );

  const trigger = collectNodes(tree).find(
    (node) => node.type === 'button' && node.props['data-date-range-trigger'] === 'true',
  );
  assert.ok(trigger);
  trigger.props.onClick();

  const openNodes = collectNodes(h.flush());
  const dateInputs = openNodes.filter((n) => n.type === 'input' && n.props.type === 'date');
  assert.equal(dateInputs.length, 2);
  assert.equal(dateInputs[0].props.min, '2026-11-20');

  const disabledDays = openNodes.filter(
    (n) =>
      n.type === 'button' &&
      String(n.props.className || '').includes('usage-range-cal-day') &&
      n.props.disabled === true,
  );
  assert.ok(disabledDays.length > 0);

  h.unmount();
});

test('UsageStatsPage runs real-time silent polling while visible and cleans up on unmount', () => {
  let intervalCb: (() => void) | null = null;
  let clearedId: number | null = null;
  const listeners = new Map<string, Set<() => void>>();
  let visibilityState = 'visible';
  let silentCalls = 0;

  const mockWindow = {
    setInterval: (cb: () => void) => {
      intervalCb = cb;
      return 77;
    },
    clearInterval: (id: number) => {
      clearedId = id;
    },
    addEventListener: (name: string, cb: () => void) => {
      const set = listeners.get(name) ?? new Set();
      set.add(cb);
      listeners.set(name, set);
    },
    removeEventListener: (name: string, cb: () => void) => {
      listeners.get(name)?.delete(cb);
    },
  };
  const mockDocument = {
    get visibilityState() {
      return visibilityState;
    },
    addEventListener: (name: string, cb: () => void) => {
      const set = listeners.get(`doc:${name}`) ?? new Set();
      set.add(cb);
      listeners.set(`doc:${name}`, set);
    },
    removeEventListener: (name: string, cb: () => void) => {
      listeners.get(`doc:${name}`)?.delete(cb);
    },
  };

  const h = loadHookModule(
    new URL('./UsageStatsPage.tsx', import.meta.url),
    {
      'react-i18next': {
        useTranslation: () => ({
          t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
          i18n: { language: 'zh-CN' },
        }),
      },
      '../components/usage/UsageCharts': {
        UsageTrendSvgChart: () => null,
        UsageAnnualHeatmap: () => null,
      },
      '../components/usage/UsageDateRangePicker': { UsageDateRangePicker: () => null },
    '../components/usage/UsageHelpTip': {
      UsageHelpTip: (props: any) => ({ type: 'mock-help-tip', props }),
    },
      '../services/unifiedUsageService': usageService,
      '../utils/platformMeta': { renderPlatformIcon: () => null },
      '../utils/tauriEventListener': { subscribeTauriEvent: () => () => {} },
      '../stores/useUnifiedUsageStore': {
        useUnifiedUsageStore: () => ({
          preset: '30d',
          customStartTs: null,
          customEndTs: null,
          customLiveEnd: false,
          platform: null,
          accountId: null,
          model: null,
          sourceKind: 'all',
          statusCode: null,
          logsPage: 1,
          logsPageSize: 20,
          activeMetric: 'tokens',
          activeTab: 'logs',
          showTokenBreakdown: false,
          loading: false,
          syncing: false,
          error: null,
          lastSync: null,
          ensureInitialSync: async () => {},
          setPreset: () => {},
          setCustomTimestampRange: () => {},
          setPlatform: () => {},
          setScope: () => {},
          setModel: () => {},
          setSourceKind: () => {},
          setStatusCode: () => {},
          setLogsPage: () => {},
          setLogsPageSize: () => {},
          setActiveMetric: () => {},
          setActiveTab: () => {},
          toggleTokenBreakdown: () => {},
          syncAndLoad: async () => {},
          silentSyncAndLoad: async () => {
            silentCalls += 1;
          },
          report: {
            availableAccounts: [],
            availablePlatforms: [],
            availableModels: [],
            byAccount: [],
            byPlatform: [],
            byModel: [],
            trends: [],
            heatmap: [],
            recentLogs: { total: 0, pageSize: 20, items: [] },
          },
        }),
      },
    },
    { window: mockWindow, document: mockDocument },
  );

  h.render(() => h.exports.UsageStatsPage());
  const runTick = intervalCb as (() => void) | null;
  assert.ok(runTick);

  // Visible interval tick triggers live sync
  runTick();
  assert.equal(silentCalls, 1);

  // Hidden tab skips background polling
  visibilityState = 'hidden';
  runTick();
  assert.equal(silentCalls, 1);

  // Returning visible triggers immediate catch-up sync
  visibilityState = 'visible';
  for (const cb of listeners.get('doc:visibilitychange') ?? []) cb();
  assert.equal(silentCalls, 2);

  // Unmount clears interval and removes listeners
  h.unmount();
  assert.equal(clearedId, 77);
  assert.equal(listeners.get('focus')?.size ?? 0, 0);
});

test('animateLogTableDiff highlights newly arrived log rows with inset fade shadow and shifts older rows', () => {
  const makeRow = () => {
    const rowCalls: Array<{ keyframes: any; options: any }> = [];
    const cells = [0, 1].map(() => {
      const cellCalls: Array<{ keyframes: any; options: any }> = [];
      return {
        calls: cellCalls,
        animate(keyframes: any, options: any) {
          cellCalls.push({ keyframes, options });
        },
      };
    });
    return {
      calls: rowCalls,
      cells,
      animate(keyframes: any, options: any) {
        rowCalls.push({ keyframes, options });
      },
    };
  };

  // Two brand new rows ("new-1", "new-2") arrive ahead of existing ("old-1", "old-2")
  const rows = [makeRow(), makeRow(), makeRow(), makeRow()];
  const tbody = { rows, animate() {} };

  const count = animateLogTableDiff({
    tbody,
    prevIds: ['old-1', 'old-2'],
    nextIds: ['new-1', 'new-2', 'old-1', 'old-2'],
    highlightColor: '#fff1e6',
    reduceMotion: false,
    getBoxShadow: () => 'none',
  });

  assert.equal(count, 2);
  // New rows 0 & 1 get inset shadow fade-out on every cell + opacity fade-in on row
  for (const idx of [0, 1]) {
    assert.equal(rows[idx].calls.length, 1);
    assert.deepEqual(rows[idx].calls[0].keyframes, [{ opacity: 0 }, { opacity: 1 }]);
    for (const cell of rows[idx].cells) {
      assert.equal(cell.calls.length, 1);
      assert.deepEqual(cell.calls[0].keyframes, [
        { boxShadow: 'inset 0 0 0 100vmax #fff1e6' },
        { boxShadow: 'inset 0 0 0 100vmax transparent' },
      ]);
      assert.equal(cell.calls[0].options.fill, 'backwards');
    }
  }
  // Existing rows 2 & 3 glide down by 2 row heights (-200% -> none) without flash highlight
  for (const idx of [2, 3]) {
    assert.equal(rows[idx].calls.length, 1);
    assert.deepEqual(rows[idx].calls[0].keyframes, [
      { transform: 'translateY(-200%)' },
      { transform: 'none' },
    ]);
    for (const cell of rows[idx].cells) {
      assert.equal(cell.calls.length, 0);
    }
  }

  // Reduced motion keeps the inset highlight fade while omitting opacity/translateY motion
  const rmRows = [makeRow(), makeRow()];
  const rmCount = animateLogTableDiff({
    tbody: { rows: rmRows, animate() {} },
    prevIds: ['old-1'],
    nextIds: ['new-1', 'old-1'],
    highlightColor: 'rgba(249, 115, 22, 0.14)',
    reduceMotion: true,
    getBoxShadow: () => 'inset -1px 0 0 rgba(0,0,0,0.08)',
  });
  assert.equal(rmCount, 1);
  assert.equal(rmRows[0].calls.length, 0);
  assert.equal(rmRows[1].calls.length, 0);
  assert.deepEqual(rmRows[0].cells[0].calls[0].keyframes, [
    { boxShadow: 'inset 0 0 0 100vmax rgba(249, 115, 22, 0.14), inset -1px 0 0 rgba(0,0,0,0.08)' },
    { boxShadow: 'inset 0 0 0 100vmax transparent, inset -1px 0 0 rgba(0,0,0,0.08)' },
  ]);
});

test('computeLogSpeed and formatLogFirstToken enforce exact gateway vs estimated session-log rules', () => {
  // Routed gateway: exact speed from first token to end (>= 100 output tokens, genMs >= 100)
  assert.deepEqual(
    computeLogSpeed({
      sourceKind: 'api_gateway',
      statusCode: 200,
      success: true,
      outputTokens: 150,
      thinkingTokens: 0,
      latencyMs: 3500,
      firstTokenMs: 1000,
    }),
    { value: '60', estimated: false },
  );

  // Routed gateway without TTFT (non-streaming) NEVER falls back to estimated (≈) speed
  assert.equal(
    computeLogSpeed({
      sourceKind: 'api_gateway',
      statusCode: 200,
      success: true,
      outputTokens: 500,
      thinkingTokens: 0,
      latencyMs: 4000,
      firstTokenMs: null,
    }),
    null,
  );

  // Routed gateway burst (> 10,000 tok/s) is excluded rather than falling back to ≈
  assert.equal(
    computeLogSpeed({
      sourceKind: 'api_gateway',
      statusCode: 200,
      success: true,
      outputTokens: 2000,
      thinkingTokens: 0,
      latencyMs: 1150,
      firstTokenMs: 1000,
    }),
    null,
  );

  // Local session log: < 200 output tokens returns null for speed
  assert.equal(
    computeLogSpeed({
      sourceKind: 'local_session',
      statusCode: 200,
      success: true,
      outputTokens: 159,
      thinkingTokens: 0,
      latencyMs: 5000,
      firstTokenMs: 1200,
    }),
    null,
  );

  // Local session log: >= 200 output tokens & >= 1000ms estimates over total duration (including TTFT)
  assert.deepEqual(
    computeLogSpeed({
      sourceKind: 'local_session',
      statusCode: 200,
      success: true,
      outputTokens: 306,
      thinkingTokens: 0,
      latencyMs: 8270,
      firstTokenMs: 8100,
    }),
    { value: '37', estimated: true },
  );

  // Non-2xx status is excluded from speed
  assert.equal(
    computeLogSpeed({
      sourceKind: 'api_gateway',
      statusCode: 429,
      success: false,
      outputTokens: 400,
      thinkingTokens: 0,
      latencyMs: 3000,
      firstTokenMs: 500,
    }),
    null,
  );

  // First token formatting: exact for gateway, ≈ for local session
  assert.deepEqual(formatLogFirstToken({ sourceKind: 'api_gateway', firstTokenMs: 1420 }), {
    text: '1.4s',
    estimated: false,
  });
  assert.deepEqual(formatLogFirstToken({ sourceKind: 'local_session', firstTokenMs: 8100 }), {
    text: '≈8.1s',
    estimated: true,
  });
  assert.equal(formatLogFirstToken({ sourceKind: 'local_session', firstTokenMs: null }), null);

  // Compact log token formatting: exact with commas under 10k, 3 sig figs at >= 10k
  assert.equal(formatLogTokensCompact(306), '306');
  assert.equal(formatLogTokensCompact(2601), '2,601');
  assert.equal(formatLogTokensCompact(5900), '5,900');
  assert.equal(formatLogTokensCompact(17_300), '17.3K');
  assert.equal(formatLogTokensCompact(348_000), '348K');

  // Timing details helper
  assert.deepEqual(
    getLogTimingDetails({ sourceKind: 'local_session', latencyMs: 8270, firstTokenMs: 8100 }),
    { durationSec: '8.3', ttftSec: '8.1', isSession: true },
  );
  assert.equal(
    getLogTimingDetails({ sourceKind: 'local_session', latencyMs: 0, firstTokenMs: null }),
    null,
  );
});

test('UsageHelpTip toggles floating explanation card on click', () => {
  const h = loadHookModule(new URL('../components/usage/UsageHelpTip.tsx', import.meta.url), {
    'react-dom': {
      createPortal: (node: unknown) => node,
    },
  });

  const initial = h.render(() =>
    h.exports.UsageHelpTip({
      title: '速度怎么算',
      body: '每秒输出多少 token，从首字算到结束。',
    }),
  );
  const initialNodes = collectNodes(initial);
  const trigger = initialNodes.find((n) => n.type === 'button' && n.props['aria-label'] === '速度怎么算');
  assert.ok(trigger);
  assert.equal(initialNodes.some((n) => n.props?.role === 'tooltip'), false);

  trigger.props.onClick({ stopPropagation() {} });
  const openNodes = collectNodes(h.flush());
  const card = openNodes.find((n) => n.props?.role === 'tooltip');
  assert.ok(card);
  const cardText = collectNodes(card)
    .flatMap((n) => (Array.isArray(n.props?.children) ? n.props.children : [n.props?.children]))
    .filter((c) => typeof c === 'string')
    .join('|');
  assert.equal(cardText, '速度怎么算|每秒输出多少 token，从首字算到结束。');

  h.unmount();
});
