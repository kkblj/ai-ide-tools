import assert from 'node:assert/strict';
import test from 'node:test';
import { loadHookModule } from '../../../tests/helpers/reactHookHarness';
import * as usageService from '../../services/unifiedUsageService';
import type { UsageMetricKey, UsageTrendPoint } from '../../types/unifiedUsage';

function samplePoint(overrides: Partial<UsageTrendPoint> = {}): UsageTrendPoint {
  return {
    bucketKey: '2026-11-27',
    label: '11-27',
    timestampSec: 1795737600,
    requests: 2,
    freshInputTokens: 200,
    outputTokens: 100,
    cacheCreationTokens: 0,
    cacheReadTokens: 800,
    thinkingTokens: 0,
    realTotalTokens: 1100,
    cacheableInputTokens: 1000,
    cacheHitRate: 0.8,
    costUsd: 0.01,
    cacheSavingsUsd: 0.005,
    ...overrides,
  };
}

function collectNodes(value: any, out: any[] = []): any[] {
  if (Array.isArray(value)) {
    value.forEach((child) => collectNodes(child, out));
    return out;
  }
  if (!value || typeof value !== 'object') return out;
  out.push(value);
  collectNodes(value.props?.children, out);
  return out;
}

test('UsageTrendSvgChart keeps hook order stable across empty -> populated -> empty transitions', () => {
  const h = loadHookModule(new URL('./UsageCharts.tsx', import.meta.url), {
    'react-i18next': {
      useTranslation: () => ({
        t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
      }),
    },
    '../../services/unifiedUsageService': usageService,
  });

  let points: UsageTrendPoint[] = [];
  let metric: UsageMetricKey = 'hitRate';

  // Render 1: empty (initial sync before report arrives)
  const emptyTree = h.render(() => h.exports.UsageTrendSvgChart({ points, metric, isHourly: false }));
  assert.equal(emptyTree.props.className, 'usage-chart-empty');

  // Render 2: pre-seeded 7 zero-activity buckets -> still renders empty state without hook mismatch
  points = [
    samplePoint({
      bucketKey: '2026-11-26',
      label: '11-26',
      requests: 0,
      freshInputTokens: 0,
      outputTokens: 0,
      cacheReadTokens: 0,
      realTotalTokens: 0,
      cacheableInputTokens: 0,
      cacheHitRate: null,
      costUsd: 0,
      cacheSavingsUsd: 0,
    }),
  ];
  const zeroTree = h.flush();
  assert.equal(zeroTree.props.className, 'usage-chart-empty');

  // Render 3: populated data arrives after sync completes (previously threw React #310)
  points = [
    samplePoint({ bucketKey: '2026-11-26', label: '11-26', cacheHitRate: 0.75 }),
    samplePoint({ bucketKey: '2026-11-27', label: '11-27', cacheHitRate: 0.9 }),
  ];
  const populatedTree = h.flush();
  assert.equal(populatedTree.props.className, 'usage-chart-wrap');
  const svgNodes = collectNodes(populatedTree);
  assert.ok(svgNodes.some((n) => n.type === 'svg'));
  assert.ok(svgNodes.some((n) => n.type === 'circle'));

  // Render 4: requests metric uses clean 3-tick integer scale (0, mid, max)
  metric = 'requests';
  const reqTree = h.flush();
  const texts = collectNodes(reqTree)
    .filter((n) => n.type === 'text' && n.props.textAnchor === 'end')
    .map((n) => String(n.props.children));
  assert.deepEqual(texts, ['0', '2', '4']);

  // Render 5: back to empty does not violate hook count either
  points = [];
  const backToEmpty = h.flush();
  assert.equal(backToEmpty.props.className, 'usage-chart-empty');

  h.unmount();
});

test('UsageTrendSvgChart formats Tokens daily chart like CC-Switch (1.7亿 / 8.5千万 / 0, MM/DD, top-rounded bars)', () => {
  const h = loadHookModule(new URL('./UsageCharts.tsx', import.meta.url), {
    'react-i18next': {
      useTranslation: () => ({
        t: (key: string, fallback: unknown) => (typeof fallback === 'string' ? fallback : key),
        i18n: { resolvedLanguage: 'zh-CN', language: 'zh-CN' },
      }),
    },
    '../../services/unifiedUsageService': usageService,
  });

  // 30 consecutive days (10/29 .. 11/27), only last 5 days have activity, peak ~1.66亿
  const start = new Date(2026, 9, 29); // 2026-10-29
  const activeTokens = new Map<string, number>([
    ['2026-11-23', 62_000_000],
    ['2026-11-24', 12_000_000],
    ['2026-11-25', 28_000_000],
    ['2026-11-26', 2_000_000],
    ['2026-11-27', 166_000_000],
  ]);
  const points: UsageTrendPoint[] = Array.from({ length: 30 }, (_, idx) => {
    const d = new Date(start);
    d.setDate(start.getDate() + idx);
    const mm = String(d.getMonth() + 1).padStart(2, '0');
    const dd = String(d.getDate()).padStart(2, '0');
    const key = `${d.getFullYear()}-${mm}-${dd}`;
    const tok = activeTokens.get(key) ?? 0;
    return samplePoint({
      bucketKey: key,
      label: `${mm}-${dd}`,
      requests: tok > 0 ? 10 : 0,
      realTotalTokens: tok,
      freshInputTokens: tok,
      outputTokens: 0,
      cacheReadTokens: 0,
    });
  });

  const tree = h.render(() =>
    h.exports.UsageTrendSvgChart({ points, metric: 'tokens', isHourly: false }),
  );
  const nodes = collectNodes(tree);

  const yTexts = nodes
    .filter((n) => n.type === 'text' && n.props.textAnchor === 'end')
    .map((n) => String(n.props.children));
  assert.deepEqual(yTexts, ['0', '8.5千万', '1.7亿']);

  // Exactly 5 non-zero bars rendered as flat-bottom, top-rounded <path> elements
  const barPaths = nodes.filter(
    (n) => n.type === 'path' && String(n.props.fill || '').includes('--usage-chart-bar'),
  );
  assert.equal(barPaths.length, 5);
  for (const bar of barPaths) {
    assert.match(String(bar.props.d), /^M[\d.]+,[\d.]+ L[\d.]+,[\d.]+ Q/);
    assert.ok(String(bar.props.d).endsWith(' Z'));
  }

  // X-axis labels use MM/DD format
  const xTexts = nodes
    .filter((n) => n.type === 'text' && n.props.textAnchor === 'middle')
    .map((n) => String(n.props.children));
  assert.ok(xTexts.includes('10/29'));
  assert.ok(xTexts.includes('11/27'));

  h.unmount();
});

test('computeNiceBarScale produces clean CC-Switch round ticks for requests and cost', () => {
  assert.deepEqual(usageService.computeNiceBarScale(148, 'requests').ticks, [0, 75, 150]);
  assert.deepEqual(usageService.computeNiceBarScale(158, 'requests').ticks, [0, 80, 160]);
  assert.deepEqual(usageService.computeNiceBarScale(730, 'requests').ticks, [0, 400, 800]);
  assert.deepEqual(usageService.computeNiceBarScale(65.66, 'cost').ticks, [0, 40, 80]);
  assert.equal(usageService.formatUsd(157.5), '$157.50');
  assert.equal(usageService.formatUsd(1120.01), '$1,120.01');
  assert.equal(usageService.formatUsdAxisTick(80), '$80');
});

test('buildHeatmapSpans builds Monday-first 53-week spans without month overlap and supports multi-year expansion', () => {
  const today = new Date(2026, 10, 27); // Friday 2026-11-27
  const spans = usageService.buildHeatmapSpans(
    [
      {
        date: '2024-06-15',
        requests: 5,
        freshInputTokens: 1000,
        outputTokens: 500,
        cacheCreationTokens: 0,
        cacheReadTokens: 2000,
        realTotalTokens: 3500,
        cacheableInputTokens: 3000,
        cacheHitRate: 0.6667,
        costUsd: 1.5,
      },
      {
        date: '2026-11-27',
        requests: 20,
        freshInputTokens: 5000,
        outputTokens: 1000,
        cacheCreationTokens: 0,
        cacheReadTokens: 45000,
        realTotalTokens: 51000,
        cacheableInputTokens: 50000,
        cacheHitRate: 0.9,
        costUsd: 12.34,
      },
    ],
    'tokens',
    today,
  );

  // Two spans needed to cover 2024-06-15 back from 2026-11-27
  assert.equal(spans.length, 3);
  const latest = spans[0];
  assert.equal(latest.weeks.length, 53);
  // Latest span starts Monday 2025-11-24 and ends Friday 2026-11-27
  assert.equal(latest.start.getFullYear(), 2025);
  assert.equal(latest.start.getMonth(), 10); // November
  assert.equal(latest.start.getDate(), 24);
  // Column 0 skips Nov because Dec starts at column 1 (< 3 columns away)
  assert.equal(latest.monthLabels[0], null);
  assert.equal(latest.monthLabels[1], 12);
  // Last column has Saturday & Sunday marked as future
  assert.equal(latest.weeks[52][4].future, false); // Fri 11/27
  assert.equal(latest.weeks[52][5].future, true);  // Sat 11/28
  assert.equal(latest.weeks[52][6].future, true);  // Sun 11/29
});
