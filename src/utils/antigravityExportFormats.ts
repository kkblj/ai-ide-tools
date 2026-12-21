export type AntigravityExportFormat = 'json' | 'rt';

export interface AntigravityExportBuildOptions {
  includeSensitiveNotes?: boolean;
}

export interface AntigravityExportBuildResult {
  format: AntigravityExportFormat;
  content: string;
  extension: 'json' | 'txt';
  filterName: 'JSON' | 'Text';
  fileNameSuffix: '' | '_rt';
  totalAccountCount: number;
  exportedCount: number;
  skippedNoRtCount: number;
  duplicateRtCount: number;
}

const ANTIGRAVITY_SENSITIVE_NOTE_KEYS = [
  'two_factor_secret',
  'account_password',
  'phone_number',
  'mail_url',
] as const;

type JsonRecord = Record<string, unknown>;

function toJsonRecord(value: unknown): JsonRecord | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as JsonRecord)
    : null;
}

function stripAntigravitySensitiveNotes(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(stripAntigravitySensitiveNotes);
  }
  const record = toJsonRecord(value);
  if (!record) {
    return value;
  }
  const copy: JsonRecord = { ...record };
  for (const key of ANTIGRAVITY_SENSITIVE_NOTE_KEYS) {
    delete copy[key];
  }
  return copy;
}

function parseAntigravityExportAccounts(rawJson: string): JsonRecord[] {
  if (!rawJson.trim()) {
    return [];
  }
  const parsed = JSON.parse(rawJson) as unknown;
  if (Array.isArray(parsed)) {
    return parsed.map(toJsonRecord).filter((item): item is JsonRecord => item !== null);
  }
  const single = toJsonRecord(parsed);
  return single ? [single] : [];
}

function extractRefreshTokenFromAccountRecord(record: JsonRecord): string | null {
  if (record.pending_oauth === true) {
    return null;
  }
  const direct =
    typeof record.refresh_token === 'string'
      ? record.refresh_token.trim()
      : typeof record.refreshToken === 'string'
        ? record.refreshToken.trim()
        : '';
  if (direct) {
    return direct;
  }

  const nestedToken = toJsonRecord(record.token);
  if (!nestedToken) {
    return null;
  }
  const nested =
    typeof nestedToken.refresh_token === 'string'
      ? nestedToken.refresh_token.trim()
      : typeof nestedToken.refreshToken === 'string'
        ? nestedToken.refreshToken.trim()
        : '';
  return nested || null;
}

export function maskAntigravityRtLine(line: string): string {
  const trimmed = line.trim();
  const length = trimmed.length;
  if (length <= 0) {
    return line;
  }
  if (trimmed.startsWith('1//') && length > 7) {
    return `1//***${trimmed.slice(-2)}`;
  }
  if (length <= 2) {
    return '*'.repeat(length);
  }
  if (length === 3) {
    return `${trimmed.slice(0, 1)}*${trimmed.slice(-1)}`;
  }
  if (length === 4) {
    return `${trimmed.slice(0, 1)}**${trimmed.slice(-1)}`;
  }
  return `${trimmed.slice(0, 2)}***${trimmed.slice(-2)}`;
}

export function maskAntigravityRtPreviewContent(content: string): string {
  if (!content) {
    return '';
  }
  return content
    .split('\n')
    .map((line) => maskAntigravityRtLine(line))
    .join('\n');
}

export function buildAntigravityExportContent(
  rawJson: string,
  format: AntigravityExportFormat,
  options: AntigravityExportBuildOptions = {},
): AntigravityExportBuildResult {
  if (format === 'json') {
    if (!rawJson) {
      return {
        format: 'json',
        content: '',
        extension: 'json',
        filterName: 'JSON',
        fileNameSuffix: '',
        totalAccountCount: 0,
        exportedCount: 0,
        skippedNoRtCount: 0,
        duplicateRtCount: 0,
      };
    }

    try {
      const parsed = JSON.parse(rawJson) as unknown;
      const accounts = Array.isArray(parsed)
        ? parsed.map(toJsonRecord).filter((item): item is JsonRecord => item !== null)
        : toJsonRecord(parsed)
          ? [parsed as JsonRecord]
          : [];
      const content = options.includeSensitiveNotes
        ? rawJson
        : JSON.stringify(stripAntigravitySensitiveNotes(parsed), null, 2);

      return {
        format: 'json',
        content,
        extension: 'json',
        filterName: 'JSON',
        fileNameSuffix: '',
        totalAccountCount: accounts.length,
        exportedCount: accounts.length,
        skippedNoRtCount: 0,
        duplicateRtCount: 0,
      };
    } catch {
      return {
        format: 'json',
        content: rawJson,
        extension: 'json',
        filterName: 'JSON',
        fileNameSuffix: '',
        totalAccountCount: 0,
        exportedCount: 0,
        skippedNoRtCount: 0,
        duplicateRtCount: 0,
      };
    }
  }

  let accounts: JsonRecord[] = [];
  try {
    accounts = parseAntigravityExportAccounts(rawJson);
  } catch {
    accounts = [];
  }

  const tokens: string[] = [];
  const seenTokens = new Set<string>();
  let skippedNoRtCount = 0;
  let duplicateRtCount = 0;

  for (const account of accounts) {
    const token = extractRefreshTokenFromAccountRecord(account);
    if (!token) {
      skippedNoRtCount += 1;
      continue;
    }
    if (seenTokens.has(token)) {
      duplicateRtCount += 1;
      continue;
    }
    seenTokens.add(token);
    tokens.push(token);
  }

  return {
    format: 'rt',
    content: tokens.join('\n'),
    extension: 'txt',
    filterName: 'Text',
    fileNameSuffix: '_rt',
    totalAccountCount: accounts.length,
    exportedCount: tokens.length,
    skippedNoRtCount,
    duplicateRtCount,
  };
}
