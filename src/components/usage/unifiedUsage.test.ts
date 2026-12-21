import assert from 'node:assert/strict';
import test from 'node:test';
import {
  buildHeatmapGrid,
  computeCacheHitRate,
  computeHitRateAxisFloor,
  formatCacheHitRate,
  formatCompactTokens,
  formatLatencyMs,
  formatUsd,
  getPlatformDisplayName,
  normalizeUsagePlatformKey,
} from '../../services/unifiedUsageService.ts';
import type { UsageHeatmapDay } from '../../types/unifiedUsage.ts';

test('computeCacheHitRate follows cacheRead / (fresh + cacheWrite + cacheRead)', () => {
  assert.equal(computeCacheHitRate(0, 0, 0), null);
  const rate = computeCacheHitRate(100, 100, 800);
  assert.ok(rate != null && Math.abs(rate - 0.8) < 1e-9);
  assert.equal(formatCacheHitRate(rate, true), '80.0%');
  assert.equal(formatCacheHitRate(0, false), '—');
});

test('computeHitRateAxisFloor zooms Y-axis neatly when cache hit rates cluster high', () => {
  assert.equal(computeHitRateAxisFloor([]), 0);
  assert.equal(computeHitRateAxisFloor([0.2, 0.9]), 0);
  // min = 0.92 => padded = 0.92 - 0.04 = 0.88 => floor to 5% = 0.85
  assert.equal(computeHitRateAxisFloor([0.92, 0.96, null, 0.99]), 0.85);
});

test('compact token, USD, latency and platform formatters produce crisp labels', () => {
  assert.equal(formatCompactTokens(0), '0');
  assert.equal(formatCompactTokens(950), '950');
  assert.equal(formatCompactTokens(12_500), '12.5K');
  assert.equal(formatCompactTokens(3_450_000), '3.45M');
  assert.equal(formatUsd(0), '$0.00');
  assert.equal(formatUsd(0.0042), '$0.0042');
  assert.equal(formatUsd(12.345), '$12.35');
  assert.equal(formatLatencyMs(0), '—');
  assert.equal(formatLatencyMs(420), '420ms');
  assert.equal(formatLatencyMs(1450), '1.45s');
  assert.equal(getPlatformDisplayName('github-copilot'), 'GitHub Copilot');
  assert.equal(getPlatformDisplayName('gemini'), 'Gemini CLI');
  assert.equal(getPlatformDisplayName('omp'), 'Oh My Pi');
  assert.equal(normalizeUsagePlatformKey('claude_manager'), 'claude');
  assert.equal(normalizeUsagePlatformKey('trae-solo-cn'), 'trae');
  assert.equal(normalizeUsagePlatformKey('all'), null);
});

test('buildHeatmapGrid produces 53-week calendar and assigns hitRate intensity levels', () => {
  const today = new Date(2026, 10, 27); // 2026-11-27
  const sampleDays: UsageHeatmapDay[] = [
    {
      date: '2026-11-27',
      requests: 12,
      freshInputTokens: 1000,
      outputTokens: 500,
      cacheCreationTokens: 0,
      cacheReadTokens: 9000,
      realTotalTokens: 10500,
      cacheableInputTokens: 10000,
      cacheHitRate: 0.9,
      costUsd: 0.12,
    },
    {
      date: '2026-11-26',
      requests: 4,
      freshInputTokens: 5000,
      outputTokens: 300,
      cacheCreationTokens: 0,
      cacheReadTokens: 2500,
      realTotalTokens: 7800,
      cacheableInputTokens: 7500,
      cacheHitRate: 0.3333,
      costUsd: 0.08,
    },
  ];

  const grid = buildHeatmapGrid(sampleDays, 'hitRate', today);
  assert.ok(grid.weeks >= 52 && grid.weeks <= 54);
  const todayCell = grid.cells.find((c) => c.date === '2026-11-27');
  const yesterdayCell = grid.cells.find((c) => c.date === '2026-11-26');
  assert.ok(todayCell);
  assert.equal(todayCell.level, 4); // 90% >= 85%
  assert.ok(yesterdayCell);
  assert.equal(yesterdayCell.level, 1); // 33.3% < 40%
});
