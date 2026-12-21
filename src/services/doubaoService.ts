import { invoke } from '@tauri-apps/api/core';
import type { DoubaoAccount, DoubaoSessionInfo } from '../types/doubao';

export interface DoubaoCookieImportEntry {
  cookie: string;
  label?: string | null;
  note?: string | null;
}

export interface DoubaoBatchImportFailure {
  preview: string;
  error: string;
}

export interface DoubaoBatchImportResult {
  imported: DoubaoAccount[];
  failed: DoubaoBatchImportFailure[];
}

export async function listDoubaoAccounts(): Promise<DoubaoAccount[]> {
  return await invoke('list_doubao_accounts');
}

export async function createDoubaoAccount(options?: {
  label?: string | null;
  note?: string | null;
  chatUrl?: string | null;
}): Promise<DoubaoAccount> {
  return await invoke('create_doubao_account', {
    label: options?.label ?? null,
    note: options?.note ?? null,
    chatUrl: options?.chatUrl ?? null,
  });
}

export async function deleteDoubaoAccount(accountId: string): Promise<void> {
  return await invoke('delete_doubao_account', { accountId });
}

export async function deleteDoubaoAccounts(accountIds: string[]): Promise<void> {
  return await invoke('delete_doubao_accounts', { accountIds });
}

export async function importDoubaoFromJson(jsonContent: string): Promise<DoubaoAccount[]> {
  return await invoke('import_doubao_from_json', { jsonContent });
}

export async function exportDoubaoAccounts(accountIds: string[]): Promise<string> {
  return await invoke('export_doubao_accounts', { accountIds });
}

export async function addDoubaoAccountWithCookie(
  cookie: string,
  options?: {
    label?: string | null;
    note?: string | null;
  },
): Promise<DoubaoAccount> {
  return await invoke('add_doubao_account_with_cookie', {
    cookie,
    label: options?.label ?? null,
    note: options?.note ?? null,
  });
}

export async function batchAddDoubaoAccountsWithCookies(
  entries: DoubaoCookieImportEntry[],
): Promise<DoubaoBatchImportResult> {
  return await invoke('batch_add_doubao_accounts_with_cookies', {
    entries: entries.map((e) => ({
      cookie: e.cookie,
      label: e.label ?? null,
      note: e.note ?? null,
    })),
  });
}

export async function updateDoubaoAccountProfile(
  accountId: string,
  options: {
    label?: string | null;
    nickname?: string | null;
    note?: string | null;
  },
): Promise<DoubaoAccount> {
  return await invoke('update_doubao_account_profile', {
    accountId,
    label: options.label ?? null,
    nickname: options.nickname ?? null,
    note: options.note ?? null,
  });
}

export async function updateDoubaoAccountTags(
  accountId: string,
  tags: string[],
): Promise<DoubaoAccount> {
  return await invoke('update_doubao_account_tags', { accountId, tags });
}

export async function updateDoubaoAccountNote(
  accountId: string,
  note: string,
): Promise<DoubaoAccount> {
  return await invoke('update_doubao_account_note', { accountId, note });
}

export async function getDoubaoAccountsIndexPath(): Promise<string> {
  return await invoke('get_doubao_accounts_index_path');
}

export async function switchDoubaoAccount(accountId: string): Promise<string> {
  return await invoke('switch_doubao_account', { accountId });
}

export async function openDoubaoWebview(
  accountId: string,
  chatUrl?: string | null,
): Promise<DoubaoSessionInfo> {
  return await invoke('open_doubao_webview', {
    accountId,
    chatUrl: chatUrl ?? null,
  });
}

export async function closeDoubaoWebview(accountId: string): Promise<void> {
  return await invoke('close_doubao_webview', { accountId });
}

export async function closeAllDoubaoWebviews(): Promise<number> {
  return await invoke('close_all_doubao_webviews');
}

export async function listDoubaoWebviewSessions(): Promise<DoubaoSessionInfo[]> {
  return await invoke('list_doubao_webview_sessions');
}

export async function syncDoubaoWebviewSession(accountId: string): Promise<DoubaoAccount> {
  return await invoke('sync_doubao_webview_session', { accountId });
}

export async function resetDoubaoAccountSession(accountId: string): Promise<DoubaoAccount> {
  return await invoke('reset_doubao_account_session', { accountId });
}
