import {
  getDoubaoAccountDisplayName,
  getDoubaoPlanBadge,
  getDoubaoUsage,
  type DoubaoAccount,
} from '../types/doubao';
import * as doubaoService from '../services/doubaoService';
import { getProviderCurrentAccountId } from '../services/providerCurrentAccountService';
import { createProviderAccountStore } from './createProviderAccountStore';

const CACHE_KEY = 'agtools.doubao.accounts.cache';
const CURRENT_ID_KEY = 'agtools.doubao.current_account_id';

export const useDoubaoAccountStore = createProviderAccountStore<DoubaoAccount>(
  CACHE_KEY,
  {
    listAccounts: doubaoService.listDoubaoAccounts,
    deleteAccount: doubaoService.deleteDoubaoAccount,
    deleteAccounts: doubaoService.deleteDoubaoAccounts,
    injectAccount: doubaoService.switchDoubaoAccount,
    refreshToken: doubaoService.syncDoubaoWebviewSession,
    refreshAllTokens: async () => {
      const sessions = await doubaoService.listDoubaoWebviewSessions();
      let ok = 0;
      for (const session of sessions) {
        try {
          await doubaoService.syncDoubaoWebviewSession(session.accountId);
          ok += 1;
        } catch {
          // ignore closed or unreachable sessions
        }
      }
      return ok;
    },
    importFromJson: doubaoService.importDoubaoFromJson,
    exportAccounts: doubaoService.exportDoubaoAccounts,
    updateAccountTags: doubaoService.updateDoubaoAccountTags,
  },
  {
    getDisplayEmail: getDoubaoAccountDisplayName,
    getPlanBadge: getDoubaoPlanBadge,
    getUsage: getDoubaoUsage,
  },
  {
    platformId: 'doubao',
    currentAccountIdKey: CURRENT_ID_KEY,
    resolveCurrentAccountId: () => getProviderCurrentAccountId('doubao'),
  },
);
