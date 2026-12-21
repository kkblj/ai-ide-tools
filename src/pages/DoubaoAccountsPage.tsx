import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  Cookie,
  Database,
  ExternalLink,
  Eye,
  EyeOff,
  FileUp,
  Globe,
  Info,
  LayoutGrid,
  List,
  Pencil,
  Plus,
  Power,
  RefreshCw,
  RotateCw,
  Search,
  Tag,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open as openFileDialog } from '@tauri-apps/plugin-dialog';
import { readTextFile } from '@tauri-apps/plugin-fs';
import { PlatformOverviewTabsHeader } from '../components/platform/PlatformOverviewTabsHeader';
import { AccountSelectionToolbar } from '../components/AccountSelectionToolbar';
import { ExportJsonModal } from '../components/ExportJsonModal';
import { ModalErrorMessage, useModalErrorState } from '../components/ModalErrorMessage';
import { PaginationControls } from '../components/PaginationControls';
import { TagEditModal } from '../components/TagEditModal';
import { AccountLastUsed } from '../components/AccountLastUsed';
import { DoubaoIcon } from '../components/icons/DoubaoIcon';
import { useDoubaoAccountStore } from '../stores/useDoubaoAccountStore';
import * as doubaoService from '../services/doubaoService';
import {
  DOUBAO_CHAT_URL,
  extractDoubaoCookieEntriesFromInput,
  getDoubaoAccountDisplayName,
  getDoubaoAccountSubtitle,
  getDoubaoStatusTone,
  isDoubaoAccountLoggedIn,
  maskDoubaoCredential,
  type DoubaoAccount,
  type DoubaoSessionInfo,
} from '../types/doubao';
import { usePlatformAccountGroups } from '../hooks/usePlatformAccountGroups';
import { assignAccountsToPlatformGroup } from '../services/platformGroupService';
import { useExportJsonModal } from '../hooks/useExportJsonModal';
import { useEscClose } from '../hooks/useEscClose';
import {
  buildPaginationPageSizeStorageKey,
  isEveryIdSelected,
  usePagination,
} from '../hooks/usePagination';
import { compareCurrentAccountFirst } from '../utils/currentAccountSort';
import { emitAccountsChanged, emitCurrentAccountChanged } from '../utils/accountSyncEvents';
import {
  isPrivacyModeEnabledByDefault,
  maskSensitiveValue,
  persistPrivacyModeEnabled,
  PRIVACY_MODE_CHANGED_EVENT,
} from '../utils/privacy';
import './DoubaoAccountsPage.css';

type DoubaoAddTab = 'webview' | 'cookie' | 'import';
type DoubaoFilterMode = 'all' | 'logged_in' | 'pending' | 'running';
type DoubaoSortKey = 'created_at' | 'last_login_at';

const FLOW_NOTICE_COLLAPSED_KEY = 'agtools.doubao.flow_notice_collapsed';
const VIEW_MODE_KEY = 'agtools.doubao.view_mode';

function readBoolSetting(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === '1' || raw === 'true') return true;
    if (raw === '0' || raw === 'false') return false;
  } catch {
    // ignore storage errors
  }
  return fallback;
}

function formatShortTime(ts?: number | null): string {
  if (!ts) return '--';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '--';
  return d.toLocaleString(undefined, {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function DoubaoAccountsPage() {
  const { t } = useTranslation();
  const {
    accounts,
    currentAccountId,
    loading,
    fetchAccounts,
    fetchCurrentAccountId,
    deleteAccounts,
    updateAccountTags,
  } = useDoubaoAccountStore();

  const clearSelection = useCallback(() => setSelected(new Set()), []);
  const grouping = usePlatformAccountGroups('doubao', clearSelection);

  const [viewMode, setViewMode] = useState<'grid' | 'list'>(() => {
    try {
      return localStorage.getItem(VIEW_MODE_KEY) === 'list' ? 'list' : 'grid';
    } catch {
      return 'grid';
    }
  });
  const [flowNoticeCollapsed, setFlowNoticeCollapsed] = useState<boolean>(() =>
    readBoolSetting(FLOW_NOTICE_COLLAPSED_KEY, false),
  );
  const [privacyMode, setPrivacyMode] = useState<boolean>(isPrivacyModeEnabledByDefault);
  const [searchQuery, setSearchQuery] = useState('');
  const [filterMode, setFilterMode] = useState<DoubaoFilterMode>('all');
  const [selectedTag, setSelectedTag] = useState('');
  const [sortBy, setSortBy] = useState<DoubaoSortKey>('created_at');
  const [sortDirection, setSortDirection] = useState<'desc' | 'asc'>('desc');
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const [activeSessions, setActiveSessions] = useState<DoubaoSessionInfo[]>([]);
  const [openingId, setOpeningId] = useState<string | null>(null);
  const [syncingIds, setSyncingIds] = useState<Set<string>>(new Set());
  const [closingId, setClosingId] = useState<string | null>(null);
  const [closingAll, setClosingAll] = useState(false);
  const [quickCreating, setQuickCreating] = useState(false);
  const [bannerMessage, setBannerMessage] = useState<{ text: string; tone?: 'error' } | null>(null);

  // Add account modal
  const [showAddModal, setShowAddModal] = useState(false);
  const [addTab, setAddTab] = useState<DoubaoAddTab>('webview');
  const [addStatus, setAddStatus] = useState<'idle' | 'loading' | 'success' | 'error'>('idle');
  const [addMessage, setAddMessage] = useState('');

  // WebView add form
  const [newAccountLabel, setNewAccountLabel] = useState('');
  const [newAccountNote, setNewAccountNote] = useState('');

  // Cookie import form
  const [cookieInput, setCookieInput] = useState('');
  const [cookieLabel, setCookieLabel] = useState('');
  const [cookieNote, setCookieNote] = useState('');
  const [cookieFailures, setCookieFailures] = useState<doubaoService.DoubaoBatchImportFailure[]>([]);

  // JSON import form
  const [jsonImportInput, setJsonImportInput] = useState('');

  // Edit profile/note modal
  const [editingAccount, setEditingAccount] = useState<DoubaoAccount | null>(null);
  const [editLabel, setEditLabel] = useState('');
  const [editNickname, setEditNickname] = useState('');
  const [editNote, setEditNote] = useState('');
  const [savingEdit, setSavingEdit] = useState(false);

  // Tag edit modal
  const [tagModalAccountId, setTagModalAccountId] = useState<string | null>(null);

  // Delete confirm modal
  const [deleteConfirm, setDeleteConfirm] = useState<{ ids: string[]; message: string } | null>(null);
  const [deleting, setDeleting] = useState(false);
  const deleteError = useModalErrorState();

  // Reset session confirm modal
  const [resetConfirmAccount, setResetConfirmAccount] = useState<DoubaoAccount | null>(null);
  const [resettingSession, setResettingSession] = useState(false);
  const autoCloseTimerRef = useRef<number | null>(null);

  const clearAutoCloseTimer = useCallback(() => {
    if (autoCloseTimerRef.current !== null) {
      window.clearTimeout(autoCloseTimerRef.current);
      autoCloseTimerRef.current = null;
    }
  }, []);

  const closeAddModal = useCallback(() => {
    clearAutoCloseTimer();
    setShowAddModal(false);
  }, [clearAutoCloseTimer]);

  const scheduleCloseAddModal = useCallback(
    (delayMs: number) => {
      clearAutoCloseTimer();
      autoCloseTimerRef.current = window.setTimeout(() => {
        autoCloseTimerRef.current = null;
        setShowAddModal(false);
      }, delayMs);
    },
    [clearAutoCloseTimer],
  );

  useEffect(() => clearAutoCloseTimer, [clearAutoCloseTimer]);

  const exportModal = useExportJsonModal({
    exportFilePrefix: 'doubao_accounts',
    exportJsonByIds: doubaoService.exportDoubaoAccounts,
    onError: (err) => {
      setBannerMessage({
        text: t('messages.exportFailed', { error: String(err) }),
        tone: 'error',
      });
    },
  });

  const refreshActiveSessions = useCallback(async (): Promise<DoubaoSessionInfo[]> => {
    try {
      const list = await doubaoService.listDoubaoWebviewSessions();
      setActiveSessions(list);
      return list;
    } catch {
      // ignore session query failure when window is closing
      return [];
    }
  }, []);

  useEffect(() => {
    void fetchAccounts();
    void fetchCurrentAccountId();
    void refreshActiveSessions();
  }, [fetchAccounts, fetchCurrentAccountId, refreshActiveSessions]);

  useEffect(() => {
    const onPrivacy = (event: Event) => {
      const next = (event as CustomEvent<boolean>).detail;
      if (typeof next === 'boolean') setPrivacyMode(next);
    };
    window.addEventListener(PRIVACY_MODE_CHANGED_EVENT, onPrivacy);
    return () => window.removeEventListener(PRIVACY_MODE_CHANGED_EVENT, onPrivacy);
  }, []);

  useEffect(() => {
    let unlistenAccount: UnlistenFn | undefined;
    let unlistenSessions: UnlistenFn | undefined;
    let disposed = false;

    void (async () => {
      try {
        const nextUnlistenAccount = await listen<{ accountId: string }>(
          'doubao:account-updated',
          () => {
            if (!disposed) {
              void fetchAccounts();
            }
          },
        );
        if (disposed) {
          nextUnlistenAccount();
          return;
        }
        unlistenAccount = nextUnlistenAccount;

        const nextUnlistenSessions = await listen('doubao:sessions-changed', () => {
          if (!disposed) {
            void refreshActiveSessions();
            void fetchAccounts();
          }
        });
        if (disposed) {
          nextUnlistenSessions();
          return;
        }
        unlistenSessions = nextUnlistenSessions;
      } catch {
        // ignore outside tauri runtime
      }
    })();

    return () => {
      disposed = true;
      unlistenAccount?.();
      unlistenSessions?.();
    };
  }, [fetchAccounts, refreshActiveSessions]);

  useEscClose(showAddModal, closeAddModal);
  useEscClose(Boolean(editingAccount), () => setEditingAccount(null));
  useEscClose(Boolean(deleteConfirm), () => setDeleteConfirm(null));
  useEscClose(Boolean(resetConfirmAccount), () => setResetConfirmAccount(null));

  const activeSessionMap = useMemo(() => {
    const map = new Map<string, DoubaoSessionInfo>();
    for (const sess of activeSessions) {
      map.set(sess.accountId, sess);
    }
    return map;
  }, [activeSessions]);

  const detectedCookies = useMemo(
    () => extractDoubaoCookieEntriesFromInput(cookieInput),
    [cookieInput],
  );

  const availableTags = useMemo(() => {
    const set = new Set<string>();
    for (const acc of accounts) {
      for (const tag of acc.tags || []) {
        const trimmed = tag.trim();
        if (trimmed) set.add(trimmed);
      }
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [accounts]);

  const maskText = useCallback(
    (value: string) => (privacyMode ? maskSensitiveValue(value, true) : value),
    [privacyMode],
  );

  const { filterAccountsByGroup } = grouping;

  const filteredAccounts = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();
    const list = filterAccountsByGroup(accounts).filter((acc) => {
      if (filterMode === 'logged_in' && !isDoubaoAccountLoggedIn(acc)) return false;
      if (filterMode === 'pending' && isDoubaoAccountLoggedIn(acc)) return false;
      if (filterMode === 'running' && !activeSessionMap.has(acc.id)) return false;

      if (selectedTag) {
        const tags = acc.tags || [];
        if (!tags.some((tag) => tag.toLowerCase() === selectedTag.toLowerCase())) return false;
      }

      if (query) {
        const hay = [
          acc.label,
          acc.nickname || '',
          acc.uid || '',
          acc.note || '',
          ...(acc.tags || []),
        ]
          .join(' ')
          .toLowerCase();
        if (!hay.includes(query)) return false;
      }
      return true;
    });

    return [...list].sort((a, b) => {
      const currentOrder = compareCurrentAccountFirst(a.id, b.id, currentAccountId);
      if (currentOrder !== 0) return currentOrder;
      const diff =
        sortBy === 'last_login_at'
          ? (a.last_login_at ?? 0) - (b.last_login_at ?? 0)
          : a.created_at - b.created_at;
      if (diff !== 0) return sortDirection === 'desc' ? -diff : diff;
      return a.label.localeCompare(b.label);
    });
  }, [
    accounts,
    activeSessionMap,
    currentAccountId,
    filterAccountsByGroup,
    filterMode,
    searchQuery,
    selectedTag,
    sortBy,
    sortDirection,
  ]);

  const pagination = usePagination({
    items: filteredAccounts,
    storageKey: buildPaginationPageSizeStorageKey('doubao'),
  });

  const paginatedIds = useMemo(
    () => pagination.pageItems.map((acc) => acc.id),
    [pagination.pageItems],
  );
  const allPaginatedSelected = isEveryIdSelected(selected, paginatedIds);

  const toggleSelect = (id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const toggleSelectAll = () => {
    if (paginatedIds.length === 0) return;
    setSelected((prev) => {
      const next = new Set(prev);
      if (allPaginatedSelected) {
        paginatedIds.forEach((id) => next.delete(id));
      } else {
        paginatedIds.forEach((id) => next.add(id));
      }
      return next;
    });
  };

  const toggleViewMode = (mode: 'grid' | 'list') => {
    setViewMode(mode);
    try {
      localStorage.setItem(VIEW_MODE_KEY, mode);
    } catch {
      // ignore
    }
  };

  const toggleFlowNotice = () => {
    setFlowNoticeCollapsed((prev) => {
      const next = !prev;
      try {
        localStorage.setItem(FLOW_NOTICE_COLLAPSED_KEY, next ? '1' : '0');
      } catch {
        // ignore
      }
      return next;
    });
  };

  const togglePrivacy = () => {
    const next = !privacyMode;
    setPrivacyMode(next);
    persistPrivacyModeEnabled(next);
  };

  const assignToActiveGroupIfNeeded = useCallback(
    async (ids: string[]) => {
      if (!ids.length || !grouping.activeGroup) return;
      try {
        await assignAccountsToPlatformGroup('doubao', grouping.activeGroup.id, ids);
        await grouping.reloadGroups();
      } catch {
        // non-fatal
      }
    },
    [grouping],
  );

  const openAddModal = (tab: DoubaoAddTab = 'webview') => {
    clearAutoCloseTimer();
    setAddTab(tab);
    setAddStatus('idle');
    setAddMessage('');
    setNewAccountLabel('');
    setNewAccountNote('');
    setCookieInput('');
    setCookieLabel('');
    setCookieNote('');
    setCookieFailures([]);
    setJsonImportInput('');
    setShowAddModal(true);
  };

  const handleOpenWebview = async (account: DoubaoAccount) => {
    setOpeningId(account.id);
    setBannerMessage(null);
    try {
      await doubaoService.openDoubaoWebview(account.id, account.chat_url ?? DOUBAO_CHAT_URL);
      await fetchCurrentAccountId();
      await refreshActiveSessions();
      await emitCurrentAccountChanged({
        platformId: 'doubao',
        accountId: account.id,
        reason: 'switch',
      });
    } catch (error) {
      setBannerMessage({
        text: t('doubao.messages.openFailed', {
          error: String(error),
          defaultValue: '打开豆包独立窗口失败：{{error}}',
        }),
        tone: 'error',
      });
    } finally {
      setOpeningId(null);
    }
  };

  const handleQuickCreateAndLogin = async () => {
    setQuickCreating(true);
    setBannerMessage(null);
    try {
      const created = await doubaoService.createDoubaoAccount({
        chatUrl: DOUBAO_CHAT_URL,
      });
      await assignToActiveGroupIfNeeded([created.id]);
      await fetchAccounts();
      await emitAccountsChanged({ platformId: 'doubao', accountId: created.id, reason: 'create' });
      await doubaoService.openDoubaoWebview(created.id, DOUBAO_CHAT_URL);
      await fetchCurrentAccountId();
      await refreshActiveSessions();
      await emitCurrentAccountChanged({
        platformId: 'doubao',
        accountId: created.id,
        reason: 'switch',
      });
      setBannerMessage({
        text: t('doubao.messages.windowOpened', {
          name: created.label,
          defaultValue: '已为「{{name}}」打开独立登录窗口，请在窗口内完成豆包登录。',
        }),
      });
    } catch (error) {
      setBannerMessage({
        text: t('doubao.messages.openFailed', {
          error: String(error),
          defaultValue: '打开豆包独立窗口失败：{{error}}',
        }),
        tone: 'error',
      });
    } finally {
      setQuickCreating(false);
    }
  };

  const handleCreateAndOpenFromModal = async () => {
    setAddStatus('loading');
    setAddMessage(t('doubao.add.creatingWindow', '正在创建独立账号并打开豆包窗口...'));
    try {
      const created = await doubaoService.createDoubaoAccount({
        label: newAccountLabel.trim() || null,
        note: newAccountNote.trim() || null,
        chatUrl: DOUBAO_CHAT_URL,
      });
      await assignToActiveGroupIfNeeded([created.id]);
      await fetchAccounts();
      await emitAccountsChanged({ platformId: 'doubao', accountId: created.id, reason: 'create' });
      await doubaoService.openDoubaoWebview(created.id, DOUBAO_CHAT_URL);
      await fetchCurrentAccountId();
      await refreshActiveSessions();
      await emitCurrentAccountChanged({
        platformId: 'doubao',
        accountId: created.id,
        reason: 'switch',
      });
      setAddStatus('success');
      setAddMessage(
        t('doubao.messages.windowOpened', {
          name: created.label,
          defaultValue: '已为「{{name}}」打开独立登录窗口，请在窗口内完成豆包登录。',
        }),
      );
      scheduleCloseAddModal(900);
    } catch (error) {
      setAddStatus('error');
      setAddMessage(String(error));
    }
  };

  const handleCookieImportSubmit = async () => {
    if (detectedCookies.length === 0) {
      setAddStatus('error');
      setAddMessage(
        t(
          'doubao.cookie.invalid',
          '未识别到有效的 sessionid 或包含 sessionid 的 Cookie 文本。',
        ),
      );
      return;
    }

    setAddStatus('loading');
    setCookieFailures([]);
    setAddMessage(
      t('doubao.cookie.importing', {
        count: detectedCookies.length,
        defaultValue: '正在导入 {{count}} 个豆包账号...',
      }),
    );

    try {
      if (detectedCookies.length === 1) {
        const account = await doubaoService.addDoubaoAccountWithCookie(detectedCookies[0], {
          label: cookieLabel.trim() || null,
          note: cookieNote.trim() || null,
        });
        await assignToActiveGroupIfNeeded([account.id]);
        await fetchAccounts();
        await emitAccountsChanged({
          platformId: 'doubao',
          accountId: account.id,
          reason: 'cookie_import',
        });
        setAddStatus('success');
        setAddMessage(
          t('doubao.cookie.success', {
            count: 1,
            defaultValue: '成功导入 {{count}} 个豆包账号',
          }),
        );
        scheduleCloseAddModal(1000);
        return;
      }

      const entries: doubaoService.DoubaoCookieImportEntry[] = detectedCookies.map((cookie, idx) => ({
        cookie,
        label: cookieLabel.trim() ? `${cookieLabel.trim()} ${idx + 1}` : null,
        note: cookieNote.trim() || null,
      }));
      const result = await doubaoService.batchAddDoubaoAccountsWithCookies(entries);
      setCookieFailures(result.failed);
      if (result.imported.length > 0) {
        await assignToActiveGroupIfNeeded(result.imported.map((a) => a.id));
        await fetchAccounts();
        await emitAccountsChanged({ platformId: 'doubao', reason: 'cookie_import' });
      }
      if (result.failed.length === 0 && result.imported.length > 0) {
        setAddStatus('success');
        setAddMessage(
          t('doubao.cookie.success', {
            count: result.imported.length,
            defaultValue: '成功导入 {{count}} 个豆包账号',
          }),
        );
        scheduleCloseAddModal(1100);
      } else if (result.imported.length > 0) {
        setAddStatus('success');
        setAddMessage(
          t('doubao.cookie.partial', {
            success: result.imported.length,
            fail: result.failed.length,
            defaultValue: '导入完成：成功 {{success}} 个，失败 {{fail}} 个',
          }),
        );
      } else {
        setAddStatus('error');
        setAddMessage(result.failed[0]?.error || t('doubao.cookie.invalid'));
      }
    } catch (error) {
      setAddStatus('error');
      setAddMessage(String(error));
    }
  };

  const handleImportJsonText = async () => {
    const trimmed = jsonImportInput.trim();
    if (!trimmed) {
      setAddStatus('error');
      setAddMessage(t('messages.jsonRequired', '请粘贴 JSON 内容'));
      return;
    }
    setAddStatus('loading');
    setAddMessage(t('common.loading', '加载中...'));
    try {
      const imported = await doubaoService.importDoubaoFromJson(trimmed);
      await assignToActiveGroupIfNeeded(imported.map((a) => a.id));
      await fetchAccounts();
      await emitAccountsChanged({ platformId: 'doubao', reason: 'import' });
      setAddStatus('success');
      setAddMessage(t('messages.importSuccess', { count: imported.length }));
      scheduleCloseAddModal(1000);
    } catch (error) {
      setAddStatus('error');
      setAddMessage(t('messages.importFailed', { error: String(error) }));
    }
  };

  const handleImportJsonFile = async () => {
    try {
      const selectedPath = await openFileDialog({
        multiple: false,
        filters: [{ name: 'JSON', extensions: ['json'] }],
      });
      if (!selectedPath || Array.isArray(selectedPath)) return;
      const content = await readTextFile(selectedPath);
      setJsonImportInput(content);
      setAddStatus('loading');
      const imported = await doubaoService.importDoubaoFromJson(content);
      await assignToActiveGroupIfNeeded(imported.map((a) => a.id));
      await fetchAccounts();
      await emitAccountsChanged({ platformId: 'doubao', reason: 'import' });
      setAddStatus('success');
      setAddMessage(t('messages.importSuccess', { count: imported.length }));
      scheduleCloseAddModal(1000);
    } catch (error) {
      setAddStatus('error');
      setAddMessage(t('messages.importFailed', { error: String(error) }));
    }
  };

  const handleSyncSession = async (accountId: string) => {
    setSyncingIds((prev) => new Set(prev).add(accountId));
    setBannerMessage(null);
    try {
      const updated = await doubaoService.syncDoubaoWebviewSession(accountId);
      await fetchAccounts();
      await emitAccountsChanged({ platformId: 'doubao', accountId, reason: 'sync' });
      setBannerMessage({
        text: isDoubaoAccountLoggedIn(updated)
          ? t('doubao.messages.syncLoggedIn', {
              name: updated.label,
              defaultValue: '已检测到「{{name}}」登录成功（Cookie 已自动加密保存）。',
            })
          : t('doubao.messages.syncPending', {
              name: updated.label,
              defaultValue: '「{{name}}」暂未检测到登录态，请先在打开的豆包窗口内完成登录。',
            }),
      });
    } catch (error) {
      setBannerMessage({ text: String(error), tone: 'error' });
    } finally {
      setSyncingIds((prev) => {
        const next = new Set(prev);
        next.delete(accountId);
        return next;
      });
    }
  };

  const handleCloseWebview = async (accountId: string) => {
    setClosingId(accountId);
    try {
      await doubaoService.closeDoubaoWebview(accountId);
      await refreshActiveSessions();
    } catch (error) {
      setBannerMessage({ text: String(error), tone: 'error' });
    } finally {
      setClosingId(null);
    }
  };

  const handleCloseAllWebviews = async () => {
    setClosingAll(true);
    try {
      await doubaoService.closeAllDoubaoWebviews();
      await refreshActiveSessions();
    } catch (error) {
      setBannerMessage({ text: String(error), tone: 'error' });
    } finally {
      setClosingAll(false);
    }
  };

  const handleRefreshAllActive = async () => {
    const sessions = await refreshActiveSessions();
    let synced = 0;
    for (const sess of sessions) {
      try {
        await doubaoService.syncDoubaoWebviewSession(sess.accountId);
        synced += 1;
      } catch {
        // ignore closed session
      }
    }
    await fetchAccounts();
    if (synced > 0) {
      await emitAccountsChanged({ platformId: 'doubao', reason: 'sync' });
      setBannerMessage({
        text: t('doubao.messages.syncedAll', {
          count: synced,
          defaultValue: '已同步 {{count}} 个运行中豆包窗口的登录状态。',
        }),
      });
    }
  };

  const openEditModal = (account: DoubaoAccount) => {
    setEditingAccount(account);
    setEditLabel(account.label);
    setEditNickname(account.nickname || '');
    setEditNote(account.note || '');
  };

  const handleSaveEdit = async () => {
    if (!editingAccount || savingEdit) return;
    setSavingEdit(true);
    try {
      await doubaoService.updateDoubaoAccountProfile(editingAccount.id, {
        label: editLabel.trim() || editingAccount.label,
        nickname: editNickname.trim(),
        note: editNote.trim(),
      });
      await fetchAccounts();
      await emitAccountsChanged({
        platformId: 'doubao',
        accountId: editingAccount.id,
        reason: 'update_profile',
      });
      setEditingAccount(null);
    } catch (error) {
      setBannerMessage({ text: String(error), tone: 'error' });
    } finally {
      setSavingEdit(false);
    }
  };

  const handleConfirmResetSession = async () => {
    if (!resetConfirmAccount || resettingSession) return;
    setResettingSession(true);
    try {
      await doubaoService.resetDoubaoAccountSession(resetConfirmAccount.id);
      await fetchAccounts();
      await refreshActiveSessions();
      await emitAccountsChanged({
        platformId: 'doubao',
        accountId: resetConfirmAccount.id,
        reason: 'reset_session',
      });
      setBannerMessage({
        text: t('doubao.messages.sessionReset', {
          name: resetConfirmAccount.label,
          defaultValue: '已清除「{{name}}」的独立会话缓存，重新打开窗口即可登录新账号。',
        }),
      });
      setResetConfirmAccount(null);
    } catch (error) {
      setBannerMessage({ text: String(error), tone: 'error' });
    } finally {
      setResettingSession(false);
    }
  };

  const requestDelete = (ids: string[]) => {
    if (!ids.length) return;
    deleteError.set(null);
    const msg =
      ids.length === 1
        ? t('accounts.deleteConfirm.single', '确认删除该账号？')
        : t('accounts.deleteConfirm.multi', {
            count: ids.length,
            defaultValue: '确认删除选中的 {{count}} 个账号？',
          });
    setDeleteConfirm({ ids, message: msg });
  };

  const handleBulkDelete = () => {
    const visibleIds = new Set(filteredAccounts.map((a) => a.id));
    const selectedVisible = Array.from(selected).filter((id) => visibleIds.has(id));
    if (!selectedVisible.length) return;
    requestDelete(selectedVisible);
  };

  const confirmDelete = async () => {
    if (!deleteConfirm || deleting) return;
    setDeleting(true);
    deleteError.set(null);
    try {
      await deleteAccounts(deleteConfirm.ids);
      setSelected((prev) => {
        const next = new Set(prev);
        deleteConfirm.ids.forEach((id) => next.delete(id));
        return next;
      });
      await refreshActiveSessions();
      setDeleteConfirm(null);
    } catch (error) {
      deleteError.set(String(error));
    } finally {
      setDeleting(false);
    }
  };

  const handleExport = async () => {
    const visibleIds = new Set(filteredAccounts.map((a) => a.id));
    const selectedVisible = Array.from(selected).filter((id) => visibleIds.has(id));
    const ids =
      selectedVisible.length > 0 ? selectedVisible : filteredAccounts.map((a) => a.id);
    if (!ids.length) return;
    await exportModal.startExport(ids);
  };

  const handleExportSingle = async (account: DoubaoAccount) => {
    await exportModal.startExport([account.id], account.label);
  };

  const renderStatusPill = (account: DoubaoAccount) => {
    const tone = getDoubaoStatusTone(account);
    const label =
      tone === 'normal'
        ? t('doubao.status.loggedIn', '已登录')
        : tone === 'expired'
          ? t('doubao.status.expired', '登录已失效')
          : t('doubao.status.pending', '待登录');
    return <span className={`doubao-status-pill ${tone}`}>{label}</span>;
  };

  const tagModalAccount = useMemo(
    () => accounts.find((acc) => acc.id === tagModalAccountId) ?? null,
    [accounts, tagModalAccountId],
  );

  return (
    <div className="main-content ghcp-accounts-page doubao-accounts-page">
      <PlatformOverviewTabsHeader platform="doubao" active="overview" tabs={['overview']} />

      {/* Collapsible flow notice */}
      <div className={`doubao-flow-notice ${flowNoticeCollapsed ? 'collapsed' : ''}`}>
        <button type="button" className="doubao-flow-notice-header" onClick={toggleFlowNotice}>
          <span className="doubao-flow-notice-title">
            <Info size={14} />
            {t('doubao.flowNotice.title', '豆包多账号独立登录说明（点击展开/收起）')}
          </span>
          <ChevronDown size={14} className={flowNoticeCollapsed ? '' : 'rotated'} />
        </button>
        {!flowNoticeCollapsed && (
          <div className="doubao-flow-notice-body">
            <p>
              {t(
                'doubao.flowNotice.desc',
                '每个豆包账号均分配物理隔离的独立浏览器环境（独立 Cookie 与存储目录），支持同时打开多个豆包账号窗口互不串号；在窗口内完成手机验证码或抖音扫码登录后会自动保存登录态，下次点击即可直达对话。',
              )}
            </p>
            <div className="doubao-flow-notice-url">
              <span>{t('doubao.flowNotice.entryLabel', '默认入口：')}</span>
              <code>{DOUBAO_CHAT_URL}</code>
            </div>
          </div>
        )}
      </div>

      {activeSessions.length > 0 && (
        <div className="doubao-active-sessions-bar">
          <span className="doubao-active-sessions-info">
            <span className="doubao-live-dot" />
            {t('doubao.sessions.runningCount', {
              count: activeSessions.length,
              defaultValue: '当前有 {{count}} 个豆包独立窗口正在运行',
            })}
          </span>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            onClick={handleCloseAllWebviews}
            disabled={closingAll}
          >
            <Power size={13} />
            {t('doubao.sessions.closeAll', '关闭全部窗口')}
          </button>
        </div>
      )}

      {bannerMessage && (
        <div className={`doubao-banner ${bannerMessage.tone === 'error' ? 'error' : 'info'}`}>
          <span>{bannerMessage.text}</span>
          <button type="button" onClick={() => setBannerMessage(null)} aria-label={t('common.close')}>
            <X size={14} />
          </button>
        </div>
      )}

      {/* Toolbar */}
      <div className="toolbar">
        <div className="toolbar-left">
          <div className="search-box">
            <Search size={16} className="search-icon" />
            <input
              type="text"
              placeholder={t('doubao.search', '搜索豆包账号名称、UID、备注或标签...')}
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
            />
          </div>

          <div className="view-switcher">
            <button
              type="button"
              className={`view-btn ${viewMode === 'list' ? 'active' : ''}`}
              onClick={() => toggleViewMode('list')}
              title={t('accounts.view.list', '列表视图')}
            >
              <List size={16} />
            </button>
            <button
              type="button"
              className={`view-btn ${viewMode === 'grid' ? 'active' : ''}`}
              onClick={() => toggleViewMode('grid')}
              title={t('accounts.view.grid', '卡片视图')}
            >
              <LayoutGrid size={16} />
            </button>
          </div>

          <select
            className="doubao-filter-select"
            value={filterMode}
            onChange={(e) => setFilterMode(e.target.value as DoubaoFilterMode)}
            aria-label={t('doubao.filter.label', '筛选状态')}
          >
            <option value="all">
              {t('doubao.filter.all', '全部账号')} ({accounts.length})
            </option>
            <option value="logged_in">{t('doubao.filter.loggedIn', '已登录')}</option>
            <option value="pending">{t('doubao.filter.pending', '待登录')}</option>
            <option value="running">{t('doubao.filter.running', '窗口运行中')}</option>
          </select>

          {availableTags.length > 0 && (
            <select
              className="doubao-filter-select"
              value={selectedTag}
              onChange={(e) => setSelectedTag(e.target.value)}
              aria-label={t('accounts.filterTags', '标签筛选')}
            >
              <option value="">{t('doubao.filter.allTags', '全部标签')}</option>
              {availableTags.map((tag) => (
                <option key={tag} value={tag}>
                  {tag}
                </option>
              ))}
            </select>
          )}

          <select
            className="doubao-filter-select"
            value={sortBy}
            onChange={(e) => setSortBy(e.target.value as DoubaoSortKey)}
            aria-label={t('doubao.sort.label', '排序')}
          >
            <option value="created_at">{t('doubao.sort.createdAt', '按创建时间')}</option>
            <option value="last_login_at">{t('doubao.sort.lastLoginAt', '按最近登录')}</option>
          </select>

          <button
            type="button"
            className="btn btn-secondary icon-only"
            onClick={() => setSortDirection((prev) => (prev === 'desc' ? 'asc' : 'desc'))}
            title={
              sortDirection === 'desc'
                ? t('accounts.sort.descTooltip', '当前：降序，点击切换为升序')
                : t('accounts.sort.ascTooltip', '当前：升序，点击切换为降序')
            }
          >
            {sortDirection === 'desc' ? <ArrowDown size={15} /> : <ArrowUp size={15} />}
          </button>
        </div>

        <div className="toolbar-right">
          <button
            type="button"
            className="btn btn-primary doubao-quick-login-btn"
            onClick={handleQuickCreateAndLogin}
            disabled={quickCreating}
            title={t('doubao.quickLoginTooltip', '新建隔离环境并立即打开豆包登录窗口')}
          >
            {quickCreating ? (
              <RefreshCw size={14} className="loading-spinner" />
            ) : (
              <Globe size={14} />
            )}
            <span>{t('doubao.quickLogin', '新窗口登录')}</span>
          </button>
          <button
            type="button"
            className="btn btn-secondary icon-only"
            onClick={() => openAddModal('webview')}
            title={t('doubao.addAccount', '添加豆包账号')}
          >
            <Plus size={16} />
          </button>
          <button
            type="button"
            className="btn btn-secondary icon-only"
            onClick={handleRefreshAllActive}
            disabled={accounts.length === 0}
            title={t('doubao.syncAllTooltip', '同步运行中窗口的登录态')}
          >
            <RefreshCw size={15} />
          </button>
          <button
            type="button"
            className="btn btn-secondary icon-only"
            onClick={togglePrivacy}
            title={
              privacyMode
                ? t('privacy.showSensitive', '显示敏感信息')
                : t('privacy.hideSensitive', '隐藏敏感信息')
            }
          >
            {privacyMode ? <EyeOff size={15} /> : <Eye size={15} />}
          </button>
          <button
            type="button"
            className="btn btn-secondary icon-only"
            onClick={() => openAddModal('import')}
            title={t('accounts.tabs.import', '导入')}
          >
            <Database size={15} />
          </button>
          <button
            type="button"
            className="btn btn-secondary icon-only"
            onClick={handleExport}
            disabled={accounts.length === 0 || exportModal.preparing}
            title={t('accounts.export', '导出')}
          >
            <Upload size={15} />
          </button>
        </div>
      </div>

      {/* Selection & Grouping Toolbar */}
      <AccountSelectionToolbar
        selectedCount={selected.size}
        allSelected={allPaginatedSelected}
        disabled={paginatedIds.length === 0}
        onToggleSelectAll={toggleSelectAll}
        onClearSelection={clearSelection}
        grouping={grouping}
        accounts={accounts}
        selectedIds={Array.from(selected)}
        actions={
          selected.size > 0 ? (
            <button
              type="button"
              className="btn btn-danger icon-only"
              onClick={handleBulkDelete}
              title={t('common.delete', '删除')}
            >
              <Trash2 size={14} />
            </button>
          ) : null
        }
      />

      {/* Empty / Loading / Content */}
      {loading && accounts.length === 0 ? (
        <div className="doubao-empty-state">
          <RefreshCw size={24} className="loading-spinner" />
          <p>{t('common.loading', '加载中...')}</p>
        </div>
      ) : filteredAccounts.length === 0 ? (
        <div className="doubao-empty-state">
          <DoubaoIcon size={44} />
          <h3>
            {accounts.length === 0
              ? t('doubao.empty.title', '还没有豆包账号')
              : t('doubao.empty.filtered', '没有匹配当前筛选条件的账号')}
          </h3>
          <p>
            {t(
              'doubao.empty.desc',
              '点击下方按钮即可为每个账号创建独立隔离的豆包网页登录环境，支持多账号同时在线、互不串号，也支持 Cookie / SessionID 快速导入。',
            )}
          </p>
          <div className="doubao-empty-actions">
            <button
              type="button"
              className="btn btn-primary"
              onClick={handleQuickCreateAndLogin}
              disabled={quickCreating}
            >
              <Globe size={15} />
              {t('doubao.empty.quickLoginBtn', '打开独立窗口登录豆包')}
            </button>
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => openAddModal('cookie')}
            >
              <Cookie size={15} />
              {t('doubao.tabs.cookie', 'Cookie / SessionID 导入')}
            </button>
          </div>
        </div>
      ) : viewMode === 'grid' ? (
        <div className="doubao-cards-grid">
          {pagination.pageItems.map((account) => {
            const isCurrent = account.id === currentAccountId;
            const isSelected = selected.has(account.id);
            const isRunning = activeSessionMap.has(account.id);
            const isSyncing = syncingIds.has(account.id);
            const isOpening = openingId === account.id;
            const isClosing = closingId === account.id;
            const displayName = getDoubaoAccountDisplayName(account);
            const subtitle = getDoubaoAccountSubtitle(account);
            const loggedIn = isDoubaoAccountLoggedIn(account);

            return (
              <div
                key={account.id}
                className={`doubao-account-card ${isCurrent ? 'current' : ''} ${isRunning ? 'running' : ''} ${isSelected ? 'selected' : ''}`}
              >
                <div className="doubao-card-header">
                  <input
                    type="checkbox"
                    className="doubao-card-check"
                    checked={isSelected}
                    onChange={() => toggleSelect(account.id)}
                    aria-label={displayName}
                  />
                  <div className="doubao-card-identity">
                    <div className="doubao-card-title-row">
                      <span className="doubao-card-name" title={displayName}>
                        {maskText(displayName)}
                      </span>
                      {isCurrent && (
                        <span className="doubao-current-pill">
                          {t('accounts.status.current', '当前')}
                        </span>
                      )}
                      {renderStatusPill(account)}
                      {isRunning && (
                        <span className="doubao-status-pill running">
                          <span className="doubao-live-dot" />
                          {t('doubao.status.running', '运行中')}
                        </span>
                      )}
                    </div>
                    {subtitle && (
                      <div className="doubao-card-subtitle" title={subtitle}>
                        {maskText(subtitle)}
                      </div>
                    )}
                  </div>
                </div>

                <div className="doubao-session-box">
                  <div className="doubao-session-row main">
                    <span>{t('doubao.card.sessionLabel', '会话凭证')}</span>
                    <span className="doubao-session-value">
                      {loggedIn
                        ? maskDoubaoCredential(account.session_id)
                        : t('doubao.card.notLoggedIn', '尚未在独立窗口登录')}
                    </span>
                  </div>
                  <div className="doubao-session-row">
                    <span>{t('doubao.card.cookies', '已保存 Cookie')}</span>
                    <span>{account.cookie_count ?? 0}</span>
                  </div>
                  <div className="doubao-session-row">
                    <span>{t('doubao.card.lastLogin', '最近登录')}</span>
                    <span>{formatShortTime(account.last_login_at)}</span>
                  </div>
                </div>

                {account.tags && account.tags.length > 0 && (
                  <div className="doubao-tags-row">
                    {account.tags.map((tag) => (
                      <span key={tag} className="doubao-tag-chip">
                        {tag}
                      </span>
                    ))}
                  </div>
                )}

                {account.note && (
                  <div className="doubao-card-note" title={account.note}>
                    {account.note}
                  </div>
                )}

                <div className="doubao-card-meta">
                  <AccountLastUsed
                    accountId={account.id}
                    lastSwitchedAt={account.last_switched_at}
                    createdAt={account.created_at}
                    refreshAt={account.last_checked_at}
                    formatDate={formatShortTime}
                  />
                  <span>{formatShortTime(account.created_at)}</span>
                </div>

                <div className="doubao-card-actions">
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={() => handleOpenWebview(account)}
                    disabled={isOpening}
                  >
                    {isOpening ? (
                      <RefreshCw size={13} className="loading-spinner" />
                    ) : isRunning ? (
                      <ExternalLink size={13} />
                    ) : loggedIn ? (
                      <ExternalLink size={13} />
                    ) : (
                      <Globe size={13} />
                    )}
                    <span>
                      {isRunning
                        ? t('doubao.actions.focusWindow', '聚焦窗口')
                        : loggedIn
                          ? t('doubao.actions.openChat', '打开豆包')
                          : t('doubao.actions.loginWindow', '登录豆包')}
                    </span>
                  </button>

                  {isRunning && (
                    <>
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm icon-only"
                        onClick={() => handleSyncSession(account.id)}
                        disabled={isSyncing}
                        title={t('doubao.actions.syncSession', '立即同步窗口登录态')}
                      >
                        <RefreshCw size={13} className={isSyncing ? 'loading-spinner' : ''} />
                      </button>
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm icon-only"
                        onClick={() => handleCloseWebview(account.id)}
                        disabled={isClosing}
                        title={t('doubao.actions.closeWindow', '关闭独立窗口')}
                      >
                        <Power size={13} />
                      </button>
                    </>
                  )}

                  <button
                    type="button"
                    className="btn btn-secondary btn-sm icon-only"
                    onClick={() => openEditModal(account)}
                    title={t('doubao.actions.editProfile', '重命名 / 编辑备注')}
                  >
                    <Pencil size={13} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm icon-only"
                    onClick={() => setTagModalAccountId(account.id)}
                    title={t('accounts.tagButton', '编辑标签')}
                  >
                    <Tag size={13} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm icon-only"
                    onClick={() => setResetConfirmAccount(account)}
                    title={t('doubao.actions.resetSession', '清除独立登录态')}
                  >
                    <RotateCw size={13} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm icon-only"
                    onClick={() => handleExportSingle(account)}
                    title={t('accounts.export', '导出')}
                  >
                    <Upload size={13} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm icon-only danger"
                    onClick={() => requestDelete([account.id])}
                    title={t('common.delete', '删除')}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      ) : (
        <div className="doubao-table-wrap">
          <table className="doubao-table">
            <thead>
              <tr>
                <th style={{ width: 36 }}>
                  <input
                    type="checkbox"
                    checked={allPaginatedSelected}
                    onChange={toggleSelectAll}
                  />
                </th>
                <th>{t('doubao.table.account', '账号')}</th>
                <th>{t('doubao.table.status', '登录态')}</th>
                <th>{t('doubao.table.session', '会话凭证')}</th>
                <th>{t('doubao.table.lastLogin', '最近登录')}</th>
                <th style={{ textAlign: 'right' }}>{t('common.shared.columns.actions', '操作')}</th>
              </tr>
            </thead>
            <tbody>
              {pagination.pageItems.map((account) => {
                const isCurrent = account.id === currentAccountId;
                const isRunning = activeSessionMap.has(account.id);
                const loggedIn = isDoubaoAccountLoggedIn(account);
                const displayName = getDoubaoAccountDisplayName(account);

                return (
                  <tr key={account.id} className={isCurrent ? 'current' : ''}>
                    <td>
                      <input
                        type="checkbox"
                        checked={selected.has(account.id)}
                        onChange={() => toggleSelect(account.id)}
                      />
                    </td>
                    <td>
                      <div className="doubao-table-account">
                        <strong>{maskText(displayName)}</strong>
                        {isCurrent && (
                          <span className="doubao-current-pill">
                            {t('accounts.status.current', '当前')}
                          </span>
                        )}
                        {isRunning && (
                          <span className="doubao-status-pill running">
                            <span className="doubao-live-dot" />
                            {t('doubao.status.running', '运行中')}
                          </span>
                        )}
                      </div>
                      {account.note && (
                        <div className="doubao-card-subtitle">{account.note}</div>
                      )}
                    </td>
                    <td>{renderStatusPill(account)}</td>
                    <td className="doubao-session-value">
                      {loggedIn ? maskDoubaoCredential(account.session_id) : '--'}
                    </td>
                    <td>{formatShortTime(account.last_login_at)}</td>
                    <td style={{ textAlign: 'right' }}>
                      <div className="doubao-table-actions">
                        <button
                          type="button"
                          className="btn btn-primary btn-sm"
                          onClick={() => handleOpenWebview(account)}
                          disabled={openingId === account.id}
                        >
                          <ExternalLink size={12} />
                          <span>
                            {isRunning
                              ? t('doubao.actions.focusWindow', '聚焦窗口')
                              : loggedIn
                                ? t('doubao.actions.openChat', '打开豆包')
                                : t('doubao.actions.loginWindow', '登录豆包')}
                          </span>
                        </button>
                        {isRunning && (
                          <button
                            type="button"
                            className="btn btn-secondary btn-sm icon-only"
                            onClick={() => handleCloseWebview(account.id)}
                            title={t('doubao.actions.closeWindow', '关闭独立窗口')}
                          >
                            <Power size={12} />
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-secondary btn-sm icon-only"
                          onClick={() => openEditModal(account)}
                          title={t('doubao.actions.editProfile', '重命名 / 编辑备注')}
                        >
                          <Pencil size={12} />
                        </button>
                        <button
                          type="button"
                          className="btn btn-secondary btn-sm icon-only danger"
                          onClick={() => requestDelete([account.id])}
                          title={t('common.delete', '删除')}
                        >
                          <Trash2 size={12} />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {filteredAccounts.length > 0 && (
        <PaginationControls
          totalItems={pagination.totalItems}
          currentPage={pagination.currentPage}
          totalPages={pagination.totalPages}
          pageSize={pagination.pageSize}
          pageSizeOptions={pagination.pageSizeOptions}
          rangeStart={pagination.rangeStart}
          rangeEnd={pagination.rangeEnd}
          canGoPrevious={pagination.canGoPrevious}
          canGoNext={pagination.canGoNext}
          onPageSizeChange={pagination.setPageSize}
          onPreviousPage={pagination.goToPreviousPage}
          onNextPage={pagination.goToNextPage}
        />
      )}

      {/* Add Account Modal */}
      {showAddModal && (
        <div className="modal-overlay" onClick={closeAddModal}>
          <div
            className="modal add-account-modal"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="modal-header">
              <h2 className="doubao-modal-title">
                <DoubaoIcon size={20} />
                {t('doubao.addAccount', '添加豆包账号')}
              </h2>
              <button
                type="button"
                className="modal-close"
                onClick={closeAddModal}
                aria-label={t('common.close', '关闭')}
              >
                <X size={18} />
              </button>
            </div>

            <div className="modal-tabs">
              <button
                type="button"
                className={`modal-tab ${addTab === 'webview' ? 'active' : ''}`}
                onClick={() => {
                  clearAutoCloseTimer();
                  setAddTab('webview');
                  setAddStatus('idle');
                  setAddMessage('');
                }}
              >
                <Globe size={14} />
                {t('doubao.tabs.webview', '独立窗口登录')}
              </button>
              <button
                type="button"
                className={`modal-tab ${addTab === 'cookie' ? 'active' : ''}`}
                onClick={() => {
                  clearAutoCloseTimer();
                  setAddTab('cookie');
                  setAddStatus('idle');
                  setAddMessage('');
                }}
              >
                <Cookie size={14} />
                {t('doubao.tabs.cookie', 'Cookie / SessionID')}
              </button>
              <button
                type="button"
                className={`modal-tab ${addTab === 'import' ? 'active' : ''}`}
                onClick={() => {
                  clearAutoCloseTimer();
                  setAddTab('import');
                  setAddStatus('idle');
                  setAddMessage('');
                }}
              >
                <Database size={14} />
                {t('doubao.tabs.import', 'JSON 导入')}
              </button>
            </div>

            <div className="modal-body">
              {addTab === 'webview' && (
                <div className="doubao-form-grid">
                  <p className="add-panel-desc">
                    {t(
                      'doubao.add.webviewDesc',
                      '为新账号创建物理隔离的独立浏览器环境并直接打开豆包官网，在窗口内使用手机号验证码或抖音扫码登录即可自动同步状态，支持同时登录多个账号。',
                    )}
                  </p>
                  <div className="doubao-form-field">
                    <label>{t('doubao.add.labelField', '账号名称（可选）')}</label>
                    <input
                      type="text"
                      value={newAccountLabel}
                      onChange={(e) => setNewAccountLabel(e.target.value)}
                      placeholder={t('doubao.add.labelPlaceholder', '例如：主号 / 工作号 / 手机号尾号')}
                      disabled={addStatus === 'loading'}
                    />
                  </div>
                  <div className="doubao-form-field">
                    <label>{t('doubao.add.noteField', '备注（可选）')}</label>
                    <input
                      type="text"
                      value={newAccountNote}
                      onChange={(e) => setNewAccountNote(e.target.value)}
                      placeholder={t('doubao.add.notePlaceholder', '记录用途或绑定信息')}
                      disabled={addStatus === 'loading'}
                    />
                  </div>
                  <div className="doubao-url-preview">
                    <span>{t('doubao.flowNotice.entryLabel', '默认入口：')}</span>
                    <code>{DOUBAO_CHAT_URL}</code>
                  </div>
                  <div className="modal-actions">
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleCreateAndOpenFromModal}
                      disabled={addStatus === 'loading'}
                    >
                      {addStatus === 'loading' ? (
                        <RefreshCw size={14} className="loading-spinner" />
                      ) : (
                        <Globe size={14} />
                      )}
                      {t('doubao.add.openLoginBtn', '创建并打开豆包登录窗口')}
                    </button>
                  </div>
                </div>
              )}

              {addTab === 'cookie' && (
                <div className="doubao-form-grid">
                  <p className="add-panel-desc">
                    {t(
                      'doubao.cookie.desc',
                      '粘贴浏览器导出的豆包 Cookie（含 sessionid / sessionid_ss / sid_tt）、Cookie JSON 数组或每行一个 sessionid，支持批量导入并在打开窗口时自动注入登录态。',
                    )}
                  </p>
                  <div className="doubao-form-field">
                    <label>{t('doubao.add.labelField', '账号名称（可选）')}</label>
                    <input
                      type="text"
                      value={cookieLabel}
                      onChange={(e) => setCookieLabel(e.target.value)}
                      placeholder={t('doubao.add.labelPlaceholder', '例如：主号 / 工作号 / 手机号尾号')}
                      disabled={addStatus === 'loading'}
                    />
                  </div>
                  <div className="doubao-form-field">
                    <label>{t('doubao.add.noteField', '备注（可选）')}</label>
                    <input
                      type="text"
                      value={cookieNote}
                      onChange={(e) => setCookieNote(e.target.value)}
                      placeholder={t('doubao.add.notePlaceholder', '记录用途或绑定信息')}
                      disabled={addStatus === 'loading'}
                    />
                  </div>
                  <div className="doubao-detected-bar">
                    <span>{t('doubao.cookie.inputLabel', 'Cookie / SessionID 输入')}</span>
                    <span
                      className={`doubao-detected-pill ${detectedCookies.length === 0 ? 'empty' : ''}`}
                    >
                      {detectedCookies.length > 0
                        ? t('doubao.cookie.detectedCount', {
                            count: detectedCookies.length,
                            defaultValue: '已识别 {{count}} 条凭证',
                          })
                        : t('doubao.cookie.detectedEmpty', '等待输入 sessionid...')}
                    </span>
                  </div>
                  <div className="doubao-form-field">
                    <textarea
                      rows={5}
                      value={cookieInput}
                      onChange={(e) => setCookieInput(e.target.value)}
                      placeholder={t(
                        'doubao.cookie.placeholder',
                        '粘贴 sessionid=xxxx; uid_tt=xxxx（每行一个账号），或直接粘贴 Cookie JSON 数组',
                      )}
                      disabled={addStatus === 'loading'}
                    />
                  </div>

                  {cookieFailures.length > 0 && (
                    <div className="doubao-banner error">
                      <span>
                        {cookieFailures
                          .map((f) => `${f.preview}: ${f.error}`)
                          .join(' | ')}
                      </span>
                    </div>
                  )}

                  <div className="modal-actions">
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleCookieImportSubmit}
                      disabled={addStatus === 'loading' || detectedCookies.length === 0}
                    >
                      <Cookie size={14} />
                      {detectedCookies.length > 1
                        ? t('doubao.cookie.batchImportBtn', {
                            count: detectedCookies.length,
                            defaultValue: '批量导入 ({{count}})',
                          })
                        : t('doubao.cookie.importBtn', '导入账号')}
                    </button>
                  </div>
                </div>
              )}

              {addTab === 'import' && (
                <div className="doubao-form-grid">
                  <p className="add-panel-desc">
                    {t(
                      'doubao.import.desc',
                      '从本软件导出的豆包 JSON 备份文件恢复多账号配置与会话凭证。',
                    )}
                  </p>
                  <div>
                    <button
                      type="button"
                      className="btn btn-secondary"
                      onClick={handleImportJsonFile}
                      disabled={addStatus === 'loading'}
                    >
                      <FileUp size={14} />
                      {t('modals.import.fromFiles', '从文件导入')}
                    </button>
                  </div>
                  <div className="doubao-form-field">
                    <textarea
                      rows={6}
                      value={jsonImportInput}
                      onChange={(e) => setJsonImportInput(e.target.value)}
                      placeholder={t('doubao.import.placeholder', '粘贴豆包账号 JSON 数组...')}
                      disabled={addStatus === 'loading'}
                    />
                  </div>
                  <div className="modal-actions">
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleImportJsonText}
                      disabled={addStatus === 'loading'}
                    >
                      {t('modals.import.importBtn', '导入')}
                    </button>
                  </div>
                </div>
              )}

              {addMessage && (
                <div className={`add-feedback ${addStatus}`}>{addMessage}</div>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Edit Profile / Note Modal */}
      {editingAccount && (
        <div className="modal-overlay" onClick={() => setEditingAccount(null)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('doubao.edit.title', '编辑豆包账号信息')}</h2>
              <button
                type="button"
                className="modal-close"
                onClick={() => setEditingAccount(null)}
                aria-label={t('common.close', '关闭')}
              >
                <X size={18} />
              </button>
            </div>
            <div className="modal-body">
              <div className="doubao-form-grid">
                <div className="doubao-form-field">
                  <label>{t('doubao.edit.label', '账号名称')}</label>
                  <input
                    type="text"
                    value={editLabel}
                    onChange={(e) => setEditLabel(e.target.value)}
                  />
                </div>
                <div className="doubao-form-field">
                  <label>{t('doubao.edit.nickname', '豆包昵称 / 手机号（可选）')}</label>
                  <input
                    type="text"
                    value={editNickname}
                    onChange={(e) => setEditNickname(e.target.value)}
                  />
                </div>
                <div className="doubao-form-field">
                  <label>{t('doubao.edit.note', '备注')}</label>
                  <textarea
                    rows={3}
                    value={editNote}
                    onChange={(e) => setEditNote(e.target.value)}
                  />
                </div>
              </div>
            </div>
            <div className="modal-footer">
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => setEditingAccount(null)}
                disabled={savingEdit}
              >
                {t('common.cancel', '取消')}
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={handleSaveEdit}
                disabled={savingEdit}
              >
                {t('common.save', '保存')}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Reset Session Confirm Modal */}
      {resetConfirmAccount && (
        <div className="modal-overlay" onClick={() => setResetConfirmAccount(null)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('doubao.reset.title', '清除独立登录态')}</h2>
              <button
                type="button"
                className="modal-close"
                onClick={() => setResetConfirmAccount(null)}
                aria-label={t('common.close', '关闭')}
              >
                <X size={18} />
              </button>
            </div>
            <div className="modal-body">
              <p>
                {t('doubao.reset.confirm', {
                  name: resetConfirmAccount.label,
                  defaultValue:
                    '确认清除「{{name}}」的独立浏览器 Cookie 与缓存目录吗？账号卡片本身会保留，下次打开窗口需重新登录。',
                })}
              </p>
            </div>
            <div className="modal-footer">
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => setResetConfirmAccount(null)}
                disabled={resettingSession}
              >
                {t('common.cancel', '取消')}
              </button>
              <button
                type="button"
                className="btn btn-danger"
                onClick={handleConfirmResetSession}
                disabled={resettingSession}
              >
                {t('common.confirm', '确认')}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Delete Confirm Modal */}
      {deleteConfirm && (
        <div className="modal-overlay" onClick={() => setDeleteConfirm(null)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('common.delete', '删除')}</h2>
              <button
                type="button"
                className="modal-close"
                onClick={() => setDeleteConfirm(null)}
                aria-label={t('common.close', '关闭')}
              >
                <X size={18} />
              </button>
            </div>
            <div className="modal-body">
              <ModalErrorMessage
                message={deleteError.message}
                scrollKey={deleteError.scrollKey}
              />
              <p>{deleteConfirm.message}</p>
            </div>
            <div className="modal-footer">
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => setDeleteConfirm(null)}
                disabled={deleting}
              >
                {t('common.cancel', '取消')}
              </button>
              <button
                type="button"
                className="btn btn-danger"
                onClick={confirmDelete}
                disabled={deleting}
              >
                {t('common.delete', '删除')}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Tag Edit Modal */}
      {tagModalAccount && (
        <TagEditModal
          isOpen={Boolean(tagModalAccount)}
          initialTags={tagModalAccount.tags || []}
          availableTags={availableTags}
          onClose={() => setTagModalAccountId(null)}
          onSave={async (tags) => {
            await updateAccountTags(tagModalAccount.id, tags);
            setTagModalAccountId(null);
          }}
        />
      )}

      {/* Export JSON Modal */}
      <ExportJsonModal
        isOpen={exportModal.showModal}
        title={`${t('accounts.export', '导出')} JSON`}
        jsonContent={exportModal.jsonContent}
        hidden={exportModal.hidden}
        copied={exportModal.copied}
        saving={exportModal.saving}
        savedPath={exportModal.savedPath}
        canOpenSavedDirectory={exportModal.canOpenSavedDirectory}
        pathCopied={exportModal.pathCopied}
        onClose={exportModal.closeModal}
        onToggleHidden={exportModal.toggleHidden}
        onCopyJson={exportModal.copyJson}
        onSaveJson={exportModal.saveJson}
        onOpenSavedDirectory={exportModal.openSavedDirectory}
        onCopySavedPath={exportModal.copySavedPath}
      />
    </div>
  );
}
