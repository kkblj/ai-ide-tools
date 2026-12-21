import type { CodexWakeupModelPreset } from '../../../types/codexWakeup';
import type { PelicanModelOption, PelicanPlatform } from '../../../types/codexPelican';

const PLATFORM_MODELS_STORAGE_KEY = 'agtools.pelican.platform_models.v1';
const CODEX_PRESETS_STORAGE_KEY = 'agtools.pelican.codex_presets.v1';

export const PELICAN_MODEL_CACHE_FRESH_MS = 5 * 60 * 1000;
export const PELICAN_MODEL_CACHE_PERSIST_MS = 24 * 60 * 60 * 1000;
const DEFAULT_FETCH_TIMEOUT_MS = 12_000;

interface CacheEntry {
  options: PelicanModelOption[];
  updatedAt: number;
}

const memoryCache = new Map<string, CacheEntry>();
const inFlightRequests = new Map<string, Promise<{ options: PelicanModelOption[]; ok: boolean }>>();
const scopeGeneration = new Map<string, number>();
let hydratedFromStorage = false;
let codexPresetsCache: CodexWakeupModelPreset[] | null = null;

function isPersistedEntryValid(entry: CacheEntry | undefined, now: number): entry is CacheEntry {
  return Boolean(
    entry &&
      typeof entry.updatedAt === 'number' &&
      Number.isFinite(entry.updatedAt) &&
      entry.options.length > 0 &&
      now >= entry.updatedAt &&
      now - entry.updatedAt <= PELICAN_MODEL_CACHE_PERSIST_MS,
  );
}

function isFreshEntry(entry: CacheEntry | undefined, now: number): entry is CacheEntry {
  return isPersistedEntryValid(entry, now) && now - entry.updatedAt < PELICAN_MODEL_CACHE_FRESH_MS;
}

function readLocalStorage(key: string): string | null {
  try {
    if (typeof localStorage === 'undefined') return null;
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeLocalStorage(key: string, value: string): void {
  try {
    if (typeof localStorage === 'undefined') return;
    localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or private-mode restrictions.
  }
}

export function normalizePelicanModelOptions(
  options: readonly PelicanModelOption[],
): PelicanModelOption[] {
  const deduped: PelicanModelOption[] = [];
  const seenIds = new Set<string>();
  for (const item of options) {
    const id = typeof item?.id === 'string' ? item.id.trim() : '';
    if (!id || seenIds.has(id)) continue;
    seenIds.add(id);
    const rawLabel = typeof item?.label === 'string' ? item.label.trim() : '';
    deduped.push({
      id,
      label: rawLabel || id,
      ...(typeof item?.recommended === 'boolean' ? { recommended: item.recommended } : {}),
    });
  }

  const labelCounts = new Map<string, number>();
  for (const item of deduped) {
    const key = item.label.toLowerCase();
    labelCounts.set(key, (labelCounts.get(key) ?? 0) + 1);
  }

  return deduped.map((item) => {
    const key = item.label.toLowerCase();
    if ((labelCounts.get(key) ?? 0) > 1 && key !== item.id.toLowerCase()) {
      return { ...item, label: `${item.label} (${item.id})` };
    }
    return item;
  });
}

function asOptions(entries: readonly [string, string][]): PelicanModelOption[] {
  return entries.map(([id, label], index) => ({
    id,
    label,
    recommended: index === 0 ? true : undefined,
  }));
}

export function pelicanFallbackModels(platform: PelicanPlatform): PelicanModelOption[] {
  switch (platform) {
    case 'antigravity':
      return asOptions([
        ['gemini-3.1-pro-high', 'Gemini 3.1 Pro (High)'],
        ['gemini-3.1-pro-low', 'Gemini 3.1 Pro (Low)'],
        ['gemini-2.5-flash', 'Gemini 2.5 Flash'],
        ['claude-sonnet-4-6', 'Claude Sonnet 4.6'],
        ['claude-opus-4-6-thinking', 'Claude Opus 4.6 (Thinking)'],
      ]);
    case 'claude':
      return asOptions([
        ['claude-sonnet-4-5', 'Claude Sonnet 4.5'],
        ['claude-opus-4-5', 'Claude Opus 4.5'],
        ['claude-sonnet-4-20250514', 'Claude Sonnet 4'],
        ['claude-3-7-sonnet-20250219', 'Claude 3.7 Sonnet'],
        ['claude-3-5-haiku-20241022', 'Claude 3.5 Haiku'],
      ]);
    case 'grok':
      return asOptions([
        ['grok-4.7', 'Grok 4.7'],
        ['grok-4.6', 'Grok 4.6'],
        ['grok-4.5', 'Grok 4.5'],
        ['grok-4.3', 'Grok 4.3'],
      ]);
    case 'gemini':
      return asOptions([
        ['auto', '客户端默认模型'],
        ['gemini-2.5-pro', 'Gemini 2.5 Pro'],
        ['gemini-2.5-flash', 'Gemini 2.5 Flash'],
      ]);
    case 'opencode':
    case 'openclaw':
    case 'hermes':
    case 'kimi':
    case 'pi':
    case 'omp':
      return asOptions([['auto', '客户端默认模型']]);
    case 'zed':
      return asOptions([
        ['claude-sonnet-4-5', 'Claude Sonnet 4.5'],
        ['claude-haiku-4-5', 'Claude Haiku 4.5'],
        ['claude-opus-4-5', 'Claude Opus 4.5'],
      ]);
    case 'minimaxcode':
      return asOptions([
        ['MiniMax-M2', 'MiniMax M2'],
        ['MiniMax-M2.1', 'MiniMax M2.1'],
      ]);
    case 'kiro':
      return asOptions([
        ['auto', 'Auto'],
        ['claude-sonnet-4.5', 'Claude Sonnet 4.5'],
        ['claude-sonnet-4', 'Claude Sonnet 4'],
        ['claude-haiku-4.5', 'Claude Haiku 4.5'],
        ['claude-opus-4.5', 'Claude Opus 4.5'],
      ]);
    case 'zcode':
      return asOptions([
        ['GLM-5.2', 'GLM-5.2'],
        ['glm-5-turbo', 'GLM-5 Turbo'],
        ['glm-4.7', 'GLM-4.7'],
      ]);
    case 'deepseek':
      return asOptions([
        ['deepseek-chat', 'DeepSeek Chat'],
        ['deepseek-reasoner', 'DeepSeek Reasoner'],
        ['deepseek-flash', 'DeepSeek V4.1 Flash'],
        ['deepseek-v4-pro', 'DeepSeek V4 Pro'],
      ]);
    case 'github_copilot':
      return asOptions([
        ['gpt-4.1', 'GPT-4.1'],
        ['gpt-4o', 'GPT-4o'],
        ['claude-sonnet-4', 'Claude Sonnet 4'],
        ['o3-mini', 'o3-mini'],
        ['gemini-2.5-pro', 'Gemini 2.5 Pro'],
      ]);
    case 'workbuddy':
    case 'codebuddy_cn':
    case 'codebuddy':
    case 'workbuddy_ai':
      return asOptions([
        ['auto', 'Auto'],
        ['claude-sonnet-4-5', 'Claude Sonnet 4.5'],
        ['deepseek-v3.2', 'DeepSeek V3.2'],
        ['gpt-5', 'GPT-5'],
      ]);
    case 't3code':
      return asOptions([
        ['gpt-6-astra', 'GPT-6 Astra (Codex)'],
        ['gemini-2.5-pro', 'Gemini 2.5 Pro (Antigravity)'],
        ['claude-sonnet-4-5', 'Claude Sonnet 4.5 (Claude)'],
      ]);
    default:
      return asOptions([
        ['gpt-4.1', 'GPT-4.1'],
        ['claude-sonnet-4-5', 'Claude Sonnet 4.5'],
        ['deepseek-chat', 'DeepSeek Chat'],
      ]);
  }
}

export function pelicanModelScopeKey(platform: PelicanPlatform, scopeHint?: string): string {
  const cleaned = scopeHint?.trim();
  if (
    platform === 'workbuddy' ||
    platform === 'codebuddy_cn' ||
    platform === 'codebuddy' ||
    platform === 'workbuddy_ai'
  ) {
    return `${platform}:${cleaned || 'personal'}`;
  }
  if (
    platform === 'claude' ||
    platform === 'grok' ||
    platform === 'github_copilot' ||
    platform === 'kiro'
  ) {
    return `${platform}:${cleaned || 'default'}`;
  }
  return `${platform}:global`;
}

function hydrateCacheIfNeeded(now: number): void {
  if (hydratedFromStorage) return;
  hydratedFromStorage = true;
  const raw = readLocalStorage(PLATFORM_MODELS_STORAGE_KEY);
  if (!raw) return;
  try {
    const parsed = JSON.parse(raw) as Record<string, CacheEntry>;
    if (!parsed || typeof parsed !== 'object') return;
    for (const [key, entry] of Object.entries(parsed)) {
      if (
        !entry ||
        typeof entry.updatedAt !== 'number' ||
        !Number.isFinite(entry.updatedAt) ||
        !Array.isArray(entry.options) ||
        now < entry.updatedAt ||
        now - entry.updatedAt > PELICAN_MODEL_CACHE_PERSIST_MS
      ) {
        continue;
      }
      const normalized = normalizePelicanModelOptions(entry.options);
      if (normalized.length > 0) {
        memoryCache.set(key, { options: normalized, updatedAt: entry.updatedAt });
      }
    }
  } catch {
    // Ignore corrupt persisted cache.
  }
}

function persistCache(now: number): void {
  const payload: Record<string, CacheEntry> = {};
  for (const [key, entry] of memoryCache.entries()) {
    if (isPersistedEntryValid(entry, now)) {
      payload[key] = entry;
    }
  }
  writeLocalStorage(PLATFORM_MODELS_STORAGE_KEY, JSON.stringify(payload));
}

export function getInitialPelicanModelOptions(
  platform: PelicanPlatform,
  scopeHint?: string,
  now = Date.now(),
): { options: PelicanModelOption[]; isFresh: boolean; fromCache: boolean } {
  hydrateCacheIfNeeded(now);
  const key = pelicanModelScopeKey(platform, scopeHint);
  const exact = memoryCache.get(key);
  if (isPersistedEntryValid(exact, now)) {
    return {
      options: exact.options,
      isFresh: isFreshEntry(exact, now),
      fromCache: true,
    };
  }

  return {
    options: pelicanFallbackModels(platform),
    isFresh: false,
    fromCache: false,
  };
}

const REMOTE_CATALOG_PLATFORMS = new Set<PelicanPlatform>([
  'antigravity',
  'workbuddy',
  'codebuddy_cn',
  'codebuddy',
  'workbuddy_ai',
  'kiro',
  'github_copilot',
]);

export function isPelicanFallbackModelList(
  platform: PelicanPlatform,
  options: readonly PelicanModelOption[],
): boolean {
  const fallback = pelicanFallbackModels(platform);
  if (options.length !== fallback.length) return false;
  return options.every((item, index) => item.id === fallback[index].id);
}

export async function loadPelicanPlatformModels(
  platform: PelicanPlatform,
  accountId: string | undefined,
  scopeHint: string | undefined,
  fetcher: (
    platform: PelicanPlatform,
    accountId?: string,
    forceRefresh?: boolean,
  ) => Promise<PelicanModelOption[]>,
  options?: { force?: boolean; timeoutMs?: number; now?: () => number },
): Promise<{ options: PelicanModelOption[]; ok: boolean }> {
  const force = options?.force ?? false;
  const timeoutMs = options?.timeoutMs ?? DEFAULT_FETCH_TIMEOUT_MS;
  const nowFn = options?.now ?? Date.now;
  const now = nowFn();

  hydrateCacheIfNeeded(now);
  const key = pelicanModelScopeKey(platform, scopeHint);

  if (!force) {
    const exact = memoryCache.get(key);
    if (isFreshEntry(exact, now)) {
      return { options: exact.options, ok: true };
    }
  }

  const flightKey = `${key}:${force ? 'force' : 'bg'}`;
  const existingFlight = inFlightRequests.get(flightKey);
  if (existingFlight) {
    return existingFlight;
  }

  const generation = (scopeGeneration.get(key) ?? 0) + 1;
  scopeGeneration.set(key, generation);

  let task: Promise<{ options: PelicanModelOption[]; ok: boolean }> | undefined;
  task = (async () => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const raw = await Promise.race([
        fetcher(platform, accountId, force),
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => reject(new Error('PELICAN_MODELS_TIMEOUT')), timeoutMs);
        }),
      ]);
      const normalized = normalizePelicanModelOptions(raw);
      if (normalized.length > 0) {
        const fetchedAt = nowFn();
        const existing = memoryCache.get(key);
        const remoteOnlyFallback =
          REMOTE_CATALOG_PLATFORMS.has(platform) && isPelicanFallbackModelList(platform, normalized);
        if (remoteOnlyFallback) {
          return {
            options: isPersistedEntryValid(existing, fetchedAt) ? existing.options : normalized,
            ok: false,
          };
        }
        if (scopeGeneration.get(key) !== generation) {
          return isPersistedEntryValid(existing, fetchedAt)
            ? { options: existing.options, ok: true }
            : { options: normalized, ok: false };
        }
        memoryCache.set(key, { options: normalized, updatedAt: fetchedAt });
        persistCache(fetchedAt);
        return { options: normalized, ok: true };
      }
    } catch {
      // Keep cached or fallback models intact on network or IPC error.
    } finally {
      if (timer !== undefined) clearTimeout(timer);
      if (task && inFlightRequests.get(flightKey) === task) {
        inFlightRequests.delete(flightKey);
      }
    }

    const fallback = getInitialPelicanModelOptions(platform, scopeHint, nowFn());
    return { options: fallback.options, ok: false };
  })();

  inFlightRequests.set(flightKey, task);
  return task;
}

export function getCachedCodexWakeupPresets(): CodexWakeupModelPreset[] {
  if (codexPresetsCache) return codexPresetsCache;
  const raw = readLocalStorage(CODEX_PRESETS_STORAGE_KEY);
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      codexPresetsCache = parsed.filter(
        (item): item is CodexWakeupModelPreset =>
          Boolean(item && typeof item.id === 'string' && typeof item.model === 'string'),
      );
      return codexPresetsCache;
    }
  } catch {
    // Ignore corrupt persisted cache.
  }
  return [];
}

export function setCachedCodexWakeupPresets(presets: CodexWakeupModelPreset[]): void {
  codexPresetsCache = presets;
  writeLocalStorage(CODEX_PRESETS_STORAGE_KEY, JSON.stringify(presets));
}

export function clearPelicanModelCacheForTests(): void {
  memoryCache.clear();
  inFlightRequests.clear();
  scopeGeneration.clear();
  hydratedFromStorage = false;
  codexPresetsCache = null;
}
