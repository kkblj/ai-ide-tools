export const DOUBAO_CHAT_URL =
  'https://www.doubao.com/chat/?channel=pc_lx_db_03&source=pc_lx_db_03';

export type DoubaoLoginStatus = 'logged_in' | 'pending' | 'expired' | string;

export interface DoubaoAccount {
  id: string;
  label: string;
  nickname?: string | null;
  uid?: string | null;
  session_id?: string | null;
  cookie_header?: string | null;
  login_status: DoubaoLoginStatus;
  session_expires_at?: number | null;
  cookie_count?: number;
  chat_url?: string | null;
  note?: string | null;
  tags?: string[] | null;
  created_at: number;
  last_used: number;
  last_login_at?: number | null;
  last_checked_at?: number | null;
  last_switched_at?: number | null;
}

export interface DoubaoSessionInfo {
  id: string;
  accountId: string;
  label: string;
  webviewLabel: string;
  chatUrl: string;
  startedAt: number;
}

export function isDoubaoAccountLoggedIn(account: DoubaoAccount): boolean {
  if (account.login_status === 'expired') {
    return false;
  }
  return (
    account.login_status === 'logged_in' ||
    Boolean(account.session_id && account.session_id.trim())
  );
}

export function getDoubaoAccountDisplayName(account: DoubaoAccount): string {
  const nick = account.nickname?.trim();
  const label = account.label?.trim();
  if (label && nick && label !== nick) {
    return label;
  }
  return label || nick || account.uid?.trim() || account.id;
}

export function getDoubaoAccountSubtitle(account: DoubaoAccount): string | null {
  const parts: string[] = [];
  if (account.nickname?.trim() && account.nickname.trim() !== account.label?.trim()) {
    parts.push(account.nickname.trim());
  }
  if (account.uid?.trim()) {
    parts.push(`UID: ${account.uid.trim()}`);
  }
  return parts.length > 0 ? parts.join(' · ') : null;
}

export function getDoubaoStatusTone(
  account: DoubaoAccount,
): 'normal' | 'pending' | 'expired' {
  if (account.login_status === 'expired') {
    return 'expired';
  }
  if (isDoubaoAccountLoggedIn(account)) {
    return 'normal';
  }
  return 'pending';
}

export function getDoubaoPlanBadge(account: DoubaoAccount): string {
  const tone = getDoubaoStatusTone(account);
  if (tone === 'normal') return 'Logged In';
  if (tone === 'expired') return 'Expired';
  return 'Pending';
}

export function getDoubaoUsage(_account: DoubaoAccount): {
  inlineSuggestionsUsedPercent: number | null;
  chatMessagesUsedPercent: number | null;
  allowanceResetAt: number | null;
} {
  return {
    inlineSuggestionsUsedPercent: null,
    chatMessagesUsedPercent: null,
    allowanceResetAt: null,
  };
}

export function maskDoubaoCredential(raw: string | null | undefined): string {
  const trimmed = (raw || '').trim();
  if (!trimmed) return '--';
  if (trimmed.length <= 10) return '****';
  return `${trimmed.slice(0, 4)}***${trimmed.slice(-4)}`;
}

const SESSION_COOKIE_REGEX = /\b(?:sessionid|sessionid_ss|sid_tt)=([^;\s]+)/i;

/**
 * Extracts one or more Doubao Cookie / sessionid entries from free-form text:
 * - Browser-exported Cookie JSON array (`[{ name: "sessionid", value: "..." }, ...]`)
 * - Single or multi-line `Cookie: sessionid=...; uid_tt=...` strings
 * - Single or multi-line raw `sessionid` strings
 */
export function extractDoubaoCookieEntriesFromInput(input: string): string[] {
  const trimmed = input.trim();
  if (!trimmed) return [];

  // JSON array of cookie objects (e.g. EditThisCookie / Cookie-Editor export) -> single account entry
  if (trimmed.startsWith('[')) {
    try {
      const parsed = JSON.parse(trimmed) as unknown;
      if (Array.isArray(parsed)) {
        const looksLikeCookieObjects = parsed.some(
          (item) =>
            item &&
            typeof item === 'object' &&
            typeof (item as Record<string, unknown>).name === 'string' &&
            typeof (item as Record<string, unknown>).value === 'string',
        );
        if (looksLikeCookieObjects) {
          const hasSession = parsed.some((item) => {
            const name = String((item as Record<string, unknown>)?.name || '').trim();
            const val = String((item as Record<string, unknown>)?.value || '').trim();
            return ['sessionid', 'sessionid_ss', 'sid_tt'].includes(name) && val.length > 0;
          });
          return hasSession ? [trimmed] : [];
        }
      }
    } catch {
      // Fall through to line-based parsing
    }
  }

  // Single JSON object containing cookie/sessionid
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as Record<string, unknown>;
      const candidate =
        (typeof parsed.cookie_header === 'string' && parsed.cookie_header) ||
        (typeof parsed.cookie === 'string' && parsed.cookie) ||
        (typeof parsed.session_id === 'string' && parsed.session_id) ||
        (typeof parsed.sessionid === 'string' && parsed.sessionid);
      if (candidate && candidate.trim()) {
        return [trimmed];
      }
    } catch {
      // Fall through to line-based parsing
    }
  }

  const lines = trimmed
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);

  const entries: string[] = [];
  const seen = new Set<string>();

  for (const line of lines) {
    const cleaned = line.replace(/^cookie:\s*/i, '').trim();
    if (!cleaned) continue;

    if (SESSION_COOKIE_REGEX.test(cleaned)) {
      if (!seen.has(cleaned)) {
        seen.add(cleaned);
        entries.push(cleaned);
      }
      continue;
    }

    // Raw sessionid token (hex / alphanumeric / underscore / dash, length >= 12, no spaces or `=`)
    if (!cleaned.includes('=') && !/\s/.test(cleaned) && cleaned.length >= 12) {
      if (!seen.has(cleaned)) {
        seen.add(cleaned);
        entries.push(cleaned);
      }
    }
  }

  return entries;
}
