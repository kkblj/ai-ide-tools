import { LOCAL_HISTORY_TIMEOUT } from '../hooks/useLocalHistory';
import { createPortal } from 'react-dom';
import { Plus, RefreshCw, Upload, Download, Trash2, Rocket, X, Globe, KeyRound, Database, Plug, Copy, Check, LayoutGrid, List, Search, CircleAlert, Info, RotateCw, History, ArrowDownWideNarrow, ArrowUp, ArrowDown, Wrench, Rows3, GripVertical, Eye, EyeOff, BookOpen, FileUp, ExternalLink, FolderOpen, FolderPlus, FileText, ChevronDown, Sparkles, HardDrive, Building2, User, Code2 } from 'lucide-react';
import { getAntigravityTierBadge, getQuotaClass, formatResetTimeDisplay } from '../utils/account';
import {
  maskAntigravityRtPreviewContent,
  type AntigravityExportFormat,
} from '../utils/antigravityExportFormats';
import { openUrl } from '@tauri-apps/plugin-opener';
import { TagEditModal } from '../components/TagEditModal';
import { ExportJsonModal } from '../components/ExportJsonModal';
import { PaginationControls } from '../components/PaginationControls';
import { SingleSelectFilterDropdown } from '../components/SingleSelectFilterDropdown';
import { ModalErrorMessage } from '../components/ModalErrorMessage';
import { MfaQuickCodeSelect } from '../components/MfaQuickCodeSelect';
import { ANTIGRAVITY_RESET_SORT_PREFIX } from '../utils/antigravityAccountSort';
import { OverviewTabsHeader } from '../components/OverviewTabsHeader';
import { AntigravityTokenUsageSummary } from '../components/antigravity/AntigravityTokenUsageSummary';
import { FileCorruptedModal } from '../components/FileCorruptedModal';
import { AccountSelectionToolbar } from '../components/AccountSelectionToolbar';
import { QuickSettingsPopover } from '../components/QuickSettingsPopover';
import { PlatformQuotaHistoryButton } from '../components/PlatformQuotaHistoryButton';
import { AccountTagFilterDropdown } from '../components/AccountTagFilterDropdown';
import { VALID_ACCOUNTS_FILTER_VALUE } from '../utils/accountValidityFilter';
import { getMfaOtpToken } from '../utils/mfaVault';
import { loadSavedMfaRecords } from '../services/mfaRecoveryService';
import { ANTIGRAVITY_CLIENT_LABELS, ANTIGRAVITY_DESKTOP_CLIENTS } from '../utils/antigravityRuntimeTarget';
import type { useAccountsPageController } from "./AccountsPage";

export type AccountsOverviewViewProps = Omit<ReturnType<typeof useAccountsPageController>,
  'launchAccount' | 'closeLaunchDialog' | 'confirmLaunchSwitch'>;

/** 渲染 AccountsPage 的界面；业务状态与动作统一由 Controller 提供。 */
export function AccountsOverviewView(props: AccountsOverviewViewProps) {
  const {
    grouping,
    accountNoteCopiedKey,
    accountNoteError,
    accountNoteErrorScrollKey,
    accountNoteReadStatus,
    accountNoteFieldError,
    accountNoteMailPreview,
    accountNoteMailPreviewError,
    accountNoteMailPreviewLoading,
    accountNoteMfaPickerOpen,
    accountNoteOtpToken,
    accountNotePasswordVisible,
    accountNoteSecretVisible,
    accounts,
    antigravityRuntimeTarget,
    activeAccountNoteEmail,
    activeAccountNoteForm,
    addMessage,
    addStatus,
    addTab,
    addTargetGroup,
    allPaginatedSelected,
    ANTIGRAVITY_ACCOUNT_NOTE_MAX_LENGTH,
    ANTIGRAVITY_TOKEN_BATCH_EXAMPLE,
    ANTIGRAVITY_TOKEN_SINGLE_EXAMPLE,
    antigravitySeamlessSwitchUnlocked,
    availableTags,
    clearFilterTypes,
    clearTagFilter,
    closeAccountNoteModal,
    closeAddModal,
    confirmClearSwitchHistory,
    confirmDelete,
    confirmDeleteTag,
    copiedValidationUrlAccountId,
    copyAccountNoteValue,
    currentAccount,
    customSortAccounts,
    customSortDropTargetId,
    deleteConfirm,
    deleteConfirmError,
    deleteConfirmErrorScrollKey,
    deleting,
    deletingTag,
    displayGroups,
    draggedCustomSortAccountId,
    editingAccountNoteId,
    retryAccountNoteRead,
    exportFormat,
    exportFormatOptions,
    exporting,
    exportModal,
    exportSelectionCount,
    exportSummary,
    fetchAccountNoteMailPreviewForUrl,
    fileCorruptedError,
    filteredAccounts,
    filterTypes,
    formatAntigravityMailPreviewTime,
    formatDate,
    formatMfaRecordOption,
    formatSwitchHistoryAutoReason,
    formatSwitchHistoryOrigin,
    formatSwitchHistoryStage,
    formatSwitchHistoryTrigger,
    getQuotaDisplayItems,
    groupByTag,
    handleBatchDelete,
    handleClearRtInput,
    handleClearSwitchHistory,
    handleCopyOauthUrl,
    handleCopyValidationUrl,
    handleCustomSortDragMove,
    handleCustomSortDragStart,
    handleCloseExportModal,
    handleExport,
    handleExportFormatChange,
    handleToggleExportSensitiveNotes,
    handleImportFromAllLocalSources,
    handleImportFromCustomDb,
    handleImportFromExtension,
    handleImportFromFiles,
    handleImportFromLocal,
    handleImportFromTools,
    handleOAuthAccountTypeChange,
    handleOAuthComplete,
    handleOAuthStart,
    handlePendingOAuthComplete,
    handlePendingOAuthStart,
    handleRefresh,
    handleRefreshAll,
    handleRtInputChange,
    handleRtLogin,
    handleSaveAccountNote,
    handleSavePendingOAuthAccount,
    handleSaveTags,
    handleSortByChange,
    handleSubmitOauthCallbackUrl,
    handleTokenImport,
    handleViewModeChange,
    handleWakeupSelected,
    hasAntigravityAccountNoteFormDetails,
    hasVisibleAccountGroups,
    importing,
    includeExportSensitiveNotes,
    isCustomSortActive,
    loading,
    locale,
    maskAccountText,
    message,
    mfaTimeRemaining,
    moveCustomSortAccount,
    oauthAccountNoteForm,
    oauthAccountNoteMode,
    oauthAccountType,
    oauthCallbackError,
    oauthCallbackInput,
    oauthCallbackSubmitting,
    oauthUrl,
    oauthUrlCopied,
    onNavigate,
    openAddModal,
    openOAuthAccountNoteModal,
    openSwitchHistoryModal,
    paginatedIds,
    pagination,
    pendingOAuthAccount,
    pendingOAuthEmailError,
    pendingOAuthEmailInput,
    privacyModeEnabled,
    refreshing,
    refreshingAll,
    renderCompactView,
    renderErrorMessage,
    renderGridView,
    renderListView,
    requestDeleteTag,
    resetAddModalState,
    resetCustomSortOrder,
    resolveValidationUrl,
    rtClientMode,
    rtFailures,
    rtInput,
    rtInputSummary,
    rtNote,
    rtProjectId,
    savedMfaRecords,
    savingAccountNote,
    savingPendingOAuthAccount,
    searchQuery,
    selected,
    setAccountNoteMfaPickerOpen,
    setAccountNotePasswordVisible,
    setAccountNoteSecretVisible,
    setAddTab,
    setDeleteConfirm,
    setDeleteConfirmError,
    setFileCorruptedError,
    setGroupByTag,
    setMessage,
    setOauthCallbackInput,
    setPendingOAuthEmailError,
    setPendingOAuthEmailInput,
    setRtClientMode,
    setRtNote,
    setRtProjectId,
    setSavedMfaRecords,
    setSearchQuery,
    setSelected,
    setShowCustomSortModal,
    setShowErrorModal,
    setShowQuotaModal,
    setShowSwitchHistoryModal,
    setShowTagModal,
    setShowVerificationErrorModal,
    setSortDirection,
    setSwitchHistoryClearConfirmOpen,
    setTagDeleteConfirm,
    setTagDeleteConfirmError,
    setTokenInput,
    showAddModal,
    showCustomSortModal,
    showErrorModal,
    showQuotaModal,
    showSwitchHistoryModal,
    showTagModal,
    showVerificationErrorModal,
    sortBy,
    sortDirection,
    stopCustomSortDragging,
    switchHistory,
    switchHistoryClearConfirmOpen,
    switchHistoryClearing,
    switchHistoryLoading,
    switchHistoryError,
    switchHistoryMigrating,
    refreshSwitchHistory,
    t,
    tagDeleteConfirm,
    tagDeleteConfirmError,
    tagDeleteConfirmErrorScrollKey,
    tagFilter,
    tierCounts,
    toggleAbnormalFilter,
    toggleFilterTypeValue,
    togglePrivacyMode,
    toggleSelectAll,
    toggleTagFilterValue,
    tokenInput,
    updateEditingAccountNoteForm,
    verificationDetailMap,
    verificationStatusMap,
    viewMode,
    wakeupRunning,
  } = props;

  const abnormalCount = tierCounts.VERIFICATION_REQUIRED + tierCounts.TOS_VIOLATION;
  const isAbnormalActive =
    filterTypes.includes('VERIFICATION_REQUIRED') || filterTypes.includes('TOS_VIOLATION');

  return (
    <>
      <main className="main-content accounts-page antigravity-accounts-page">
        <OverviewTabsHeader
          active="overview"
          onNavigate={onNavigate}
          onOpenManual={() => onNavigate?.('manual')}
          subtitle={t('overview.subtitle')}
        />

        <AntigravityTokenUsageSummary
          onOpenDetail={() => onNavigate?.('antigravity-usage')}
        />

        {/* 工具栏 - 参考图二风格 */}
        <div className="toolbar ag-toolbar">
          <div className="toolbar-left ag-toolbar-left">
            <div className="search-box ag-search-box">
              <Search size={15} className="search-icon" />
              <input
                type="text"
                placeholder={t('accounts.search')}
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
              />
            </div>

            <div className="view-switcher ag-view-switcher">
              <button
                type="button"
                className={`view-btn ${viewMode === 'list' ? 'active' : ''}`}
                onClick={() => handleViewModeChange('list')}
                title={t('accounts.view.list')}
                aria-label={t('accounts.view.list')}
              >
                <List size={15} />
              </button>
              <button
                type="button"
                className={`view-btn ${viewMode === 'grid' ? 'active' : ''}`}
                onClick={() => handleViewModeChange('grid')}
                title={t('accounts.view.grid')}
                aria-label={t('accounts.view.grid')}
              >
                <LayoutGrid size={15} />
              </button>
              <button
                type="button"
                className={`view-btn ${viewMode === 'compact' ? 'active' : ''}`}
                onClick={() => handleViewModeChange('compact')}
                title={t('accounts.view.compact')}
                aria-label={t('accounts.view.compact')}
              >
                <Rows3 size={15} />
              </button>
            </div>

            <div className="ag-tier-filter-pills" role="group" aria-label={t('accounts.filterLabel', '筛选')}>
              <button
                type="button"
                className={`ag-tier-filter-pill is-all${filterTypes.length === 0 ? ' active' : ''}`}
                onClick={clearFilterTypes}
              >
                <span>{t('accounts.filters.all', '全部')}</span>
                <span className="ag-tier-filter-count">{tierCounts.all}</span>
              </button>
              <button
                type="button"
                className={`ag-tier-filter-pill is-pro${filterTypes.includes('PRO') ? ' active' : ''}`}
                onClick={() => toggleFilterTypeValue('PRO')}
              >
                <span>PRO</span>
                <span className="ag-tier-filter-count">{tierCounts.PRO}</span>
              </button>
              {(tierCounts.ULTRA > 0 || filterTypes.includes('ULTRA')) && (
                <button
                  type="button"
                  className={`ag-tier-filter-pill is-ultra${filterTypes.includes('ULTRA') ? ' active' : ''}`}
                  onClick={() => toggleFilterTypeValue('ULTRA')}
                >
                  <span>ULTRA</span>
                  <span className="ag-tier-filter-count">{tierCounts.ULTRA}</span>
                </button>
              )}
              <button
                type="button"
                className={`ag-tier-filter-pill is-free${filterTypes.includes('FREE') ? ' active' : ''}`}
                onClick={() => toggleFilterTypeValue('FREE')}
              >
                <span>FREE</span>
                <span className="ag-tier-filter-count">{tierCounts.FREE}</span>
              </button>
              {(abnormalCount > 0 || isAbnormalActive) && (
                <button
                  type="button"
                  className={`ag-tier-filter-pill is-abnormal${isAbnormalActive ? ' active' : ''}`}
                  onClick={toggleAbnormalFilter}
                >
                  <span>{t('accounts.filter.abnormal', '异常')}</span>
                  <span className="ag-tier-filter-count">{abnormalCount}</span>
                </button>
              )}
              {(tierCounts.UNKNOWN > 0 || filterTypes.includes('UNKNOWN')) && (
                <button
                  type="button"
                  className={`ag-tier-filter-pill is-unknown${filterTypes.includes('UNKNOWN') ? ' active' : ''}`}
                  onClick={() => toggleFilterTypeValue('UNKNOWN')}
                >
                  <span>{t('common.unknown', '未知')}</span>
                  <span className="ag-tier-filter-count">{tierCounts.UNKNOWN}</span>
                </button>
              )}
              {filterTypes.includes(VALID_ACCOUNTS_FILTER_VALUE) && (
                <button
                  type="button"
                  className="ag-tier-filter-pill is-valid active"
                  onClick={() => toggleFilterTypeValue(VALID_ACCOUNTS_FILTER_VALUE)}
                >
                  <span>{t('common.shared.filter.validAccounts', { count: tierCounts.all, defaultValue: '有效账号 ({{count}})' })}</span>
                </button>
              )}
            </div>

            <AccountTagFilterDropdown
              availableTags={availableTags}
              selectedTags={tagFilter}
              onToggleTag={toggleTagFilterValue}
              onClear={clearTagFilter}
              onDeleteTag={requestDeleteTag}
              groupByTag={groupByTag}
              onToggleGroupByTag={setGroupByTag}
            />

            {/* 排序下拉菜单 */}
            <SingleSelectFilterDropdown
              value={sortBy}
              options={[
                {
                  value: 'overall',
                  label: t('accounts.sort.overall', '按综合配额'),
                },
                {
                  value: 'created_at',
                  label: t('accounts.sort.createdAt', '按创建时间'),
                },
                {
                  value: 'last_switched_at',
                  label: t('accounts.lastSwitchTime'),
                },
                ...displayGroups.map((group) => ({
                  value: group.id,
                  label: t('accounts.sort.byGroup', {
                    group: group.name,
                    defaultValue: `按 ${group.name} 配额`,
                  }),
                })),
                ...displayGroups.map((group) => ({
                  value: `${ANTIGRAVITY_RESET_SORT_PREFIX}${group.id}`,
                  label: t('accounts.sort.byGroupReset', {
                    group: group.name,
                    defaultValue: `按 ${group.name} 重置时间`,
                  }),
                })),
                {
                  value: 'custom',
                  label: t('common.shared.sort.custom'),
                },
              ]}
              ariaLabel={t('accounts.sortLabel', '排序')}
              icon={<ArrowDownWideNarrow size={14} />}
              onChange={handleSortByChange}
            />

            {/* 排序方向切换按钮 / 自定义排序配置按钮 */}
            {!isCustomSortActive ? (
              <button
                type="button"
                className="sort-direction-btn"
                onClick={() =>
                  setSortDirection((prev) => (prev === 'desc' ? 'asc' : 'desc'))
                }
                title={
                  sortDirection === 'desc'
                    ? t('accounts.sort.descTooltip', '当前：降序，点击切换为升序')
                    : t('accounts.sort.ascTooltip', '当前：升序，点击切换为降序')
                }
                aria-label={t('accounts.sort.toggleDirection', '切换排序方向')}
              >
                {sortDirection === 'desc' ? <ArrowDown size={15} /> : <ArrowUp size={15} />}
              </button>
            ) : (
              <button
                type="button"
                className="sort-direction-btn"
                onClick={() => setShowCustomSortModal(true)}
                title={t('common.shared.sort.customSettingsTooltip')}
                aria-label={t('common.shared.sort.customSettingsTooltip')}
              >
                <Wrench size={14} />
              </button>
            )}
          </div>

          <div className="toolbar-right ag-toolbar-right">
            <button
              type="button"
              className="ag-tb-btn ag-tb-icon-btn"
              onClick={() => openAddModal('oauth')}
              title={t('accounts.addAccount')}
              aria-label={t('accounts.addAccount')}
            >
              <Plus size={15} />
            </button>
            <button
              type="button"
              className="ag-tb-btn ag-tb-primary-blue"
              onClick={handleRefreshAll}
              disabled={refreshingAll}
              title={t('accounts.refreshAll')}
            >
              <RefreshCw
                size={14}
                className={refreshingAll ? 'loading-spinner' : ''}
              />
              <span>{t('accounts.refreshAll')}</span>
            </button>
            <button
              type="button"
              className="ag-tb-btn ag-tb-warm-amber"
              onClick={() => (selected.size > 0 ? void handleWakeupSelected() : onNavigate?.('wakeup'))}
              disabled={wakeupRunning}
              title={selected.size > 0 ? `${t('wakeup.runTest')} (${selected.size})` : t('wakeup.title')}
            >
              {wakeupRunning ? (
                <RefreshCw size={14} className="loading-spinner" />
              ) : (
                <Sparkles size={14} />
              )}
              <span>
                {selected.size > 0
                  ? `${t('wakeup.runTest')} (${selected.size})`
                  : t('wakeup.title')}
              </span>
            </button>
            <button
              type="button"
              className="ag-tb-btn ag-tb-ghost"
              onClick={() => openAddModal('import')}
              title={t('accounts.import')}
            >
              <Upload size={14} />
              <span>{t('accounts.import')}</span>
            </button>
            <button
              type="button"
              className="ag-tb-btn ag-tb-ghost export-btn"
              onClick={handleExport}
              disabled={exporting || filteredAccounts.length === 0}
              title={
                exportSelectionCount > 0
                  ? `${t('accounts.export')} (${exportSelectionCount})`
                  : t('accounts.export')
              }
            >
              <Download size={14} />
              <span>
                {exportSelectionCount > 0
                  ? `${t('accounts.export')} (${exportSelectionCount})`
                  : t('accounts.export')}
              </span>
            </button>
            <span className="ag-tb-divider" aria-hidden="true" />
            {antigravitySeamlessSwitchUnlocked && (
              <button
                type="button"
                className="btn btn-secondary icon-only ag-tb-util-btn"
                onClick={openSwitchHistoryModal}
                title={t('accounts.switchHistory.title', '切换记录')}
                aria-label={t('accounts.switchHistory.title', '切换记录')}
              >
                <History size={14} />
              </button>
            )}
            <button
              type="button"
              className="btn btn-secondary icon-only ag-tb-util-btn"
              onClick={togglePrivacyMode}
              title={
                privacyModeEnabled
                  ? t('privacy.showSensitive', '显示邮箱')
                  : t('privacy.hideSensitive', '隐藏邮箱')
              }
              aria-label={
                privacyModeEnabled
                  ? t('privacy.showSensitive', '显示邮箱')
                  : t('privacy.hideSensitive', '隐藏邮箱')
              }
            >
              {privacyModeEnabled ? <EyeOff size={14} /> : <Eye size={14} />}
            </button>
            {!grouping.activeGroupId && (
              <button
                type="button"
                className="btn btn-secondary icon-only ag-tb-util-btn"
                onClick={() => grouping.setShowManageModal(true)}
                title={t('accounts.groups.manageTitle')}
                aria-label={t('accounts.groups.manageTitle')}
              >
                <FolderOpen size={14} />
              </button>
            )}
            <PlatformQuotaHistoryButton platform="antigravity" accounts={accounts.map((account) => ({
              value: account.id, label: maskAccountText(account.email), createdAt: account.created_at,
            }))} />
            <QuickSettingsPopover
              key={antigravityRuntimeTarget}
              type="antigravity"
              antigravityRuntimeTarget={antigravityRuntimeTarget}
            />
          </div>
        </div>

        <AccountSelectionToolbar
          selectedCount={selected.size}
          allSelected={allPaginatedSelected}
          disabled={paginatedIds.length === 0}
          onToggleSelectAll={toggleSelectAll}
          onClearSelection={() => setSelected(new Set())}
          grouping={grouping}
          accounts={accounts}
          selectedIds={Array.from(selected)}
          pelicanPlatform="antigravity"
          actions={(
            <>
              <button
                className="btn btn-secondary icon-only"
                onClick={() => void handleWakeupSelected()}
                disabled={wakeupRunning || selected.size === 0}
                title={`${t('wakeup.runTest')} (${selected.size})`}
                aria-label={`${t('wakeup.runTest')} (${selected.size})`}
              >
                {wakeupRunning ? (
                  <RefreshCw size={14} className="loading-spinner" />
                ) : (
                  <Rocket size={14} />
                )}
              </button>
              <button
                className="btn btn-danger icon-only"
                onClick={handleBatchDelete}
                title={`${t('common.delete')} (${selected.size})`}
                aria-label={`${t('common.delete')} (${selected.size})`}
              >
                <Trash2 size={14} />
              </button>
            </>
          )}
        />

        {message && (
          <div
            className={`action-message${message.tone ? ` ${message.tone}` : ''}`}
          >
            <span className="action-message-text">{message.text}</span>
            <button
              className="action-message-close"
              onClick={() => setMessage(null)}
              aria-label={t('common.close')}
            >
              <X size={14} />
            </button>
          </div>
        )}

        {/* 内容区域 */}
        {loading && accounts.length === 0 ? (
          <div className="empty-state">
            <div
              className="loading-spinner"
              style={{ width: 40, height: 40 }}
            />
          </div>
        ) : accounts.length === 0 ? (
          <div className="empty-state">
            <div className="icon">
              <Rocket size={40} />
            </div>
            <h3>{t('accounts.empty.title')}</h3>
            <p>{t('accounts.empty.desc')}</p>
            <div style={{ display: 'flex', gap: '12px', justifyContent: 'center', marginTop: '16px' }}>
              <button
                className="btn btn-primary"
                onClick={() => openAddModal('oauth')}
              >
                <Plus size={18} />
                {t('accounts.empty.btn')}
              </button>
              <button
                className="btn btn-secondary"
                onClick={() => onNavigate?.('manual')}
              >
                <BookOpen size={18} />
                {t('manual.navTitle', '查阅接入手册')}
              </button>
            </div>
          </div>
        ) : filteredAccounts.length === 0 && !hasVisibleAccountGroups ? (
          <div className="empty-state">
            <h3>{t('accounts.noMatch.title')}</h3>
            <p>{t('accounts.noMatch.desc')}</p>
          </div>
        ) : viewMode === 'grid' ? (
          renderGridView()
        ) : viewMode === 'list' ? (
          renderListView()
        ) : (
          renderCompactView()
        )}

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
      </main>

      {/* Add Account Modal */}
      {showAddModal && (
        <div className="modal-overlay">
          <div
            className="modal modal-lg add-account-modal platform-account-add-modal"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <h2>{t('modals.addAccount.title')}</h2>
              <button className="modal-close" onClick={closeAddModal} aria-label={t('common.close', '关闭')}>
                <X size={20} />
              </button>
            </div>
            <div className="modal-body">
              <MfaQuickCodeSelect />
              {addTargetGroup && (
                <div className="accounts-add-target-group-hint">
                  <FolderPlus size={14} />
                  <span>
                    {t('common.shared.addAccountTargetGroup', {
                      defaultValue: '将添加到分组：{{group}}',
                      group: addTargetGroup.name,
                    })}
                  </span>
                </div>
              )}
              <div className="add-tabs">
                <button
                  className={`add-tab ${addTab === 'oauth' ? 'active' : ''}`}
                  onClick={() => {
                    setAddTab('oauth')
                    resetAddModalState()
                  }}
                >
                  <Globe size={14} /> {t('accounts.tabs.oauth')}
                </button>
                <button
                  className={`add-tab ${addTab === 'rt' ? 'active' : ''}`}
                  onClick={() => {
                    setAddTab('rt')
                    resetAddModalState()
                  }}
                >
                  <KeyRound size={14} /> {t('accounts.tabs.rt', 'Refresh Token (RT)')}
                </button>
                <button
                  className={`add-tab ${addTab === 'token' ? 'active' : ''}`}
                  onClick={() => {
                    setAddTab('token')
                    resetAddModalState()
                  }}
                >
                  <Code2 size={14} /> {t('accounts.tabs.jsonBatch', 'JSON / 批量')}
                </button>
                <button
                  className={`add-tab ${addTab === 'import' ? 'active' : ''}`}
                  onClick={() => {
                    setAddTab('import')
                    resetAddModalState()
                  }}
                >
                  <Database size={14} /> {t('accounts.tabs.import')}
                </button>
              </div>

              {addTab === 'oauth' && (
                <div className="add-panel">
                  <div className="antigravity-segmented-group">
                    <span className="antigravity-segmented-label">
                      {t('accounts.oauth.clientTypeLabel', 'Google 账号类型 / OAuth 客户端')}
                    </span>
                    <div className="antigravity-segmented" role="tablist">
                      <button
                        type="button"
                        className={`antigravity-segmented-btn ${oauthAccountType === 'personal' ? 'active' : ''}`}
                        onClick={() => handleOAuthAccountTypeChange('personal')}
                        disabled={addStatus === 'loading'}
                      >
                        <User size={13} />
                        <span>{t('accounts.oauth.clientPersonal', '个人账号 (标准版)')}</span>
                      </button>
                      <button
                        type="button"
                        className={`antigravity-segmented-btn ${oauthAccountType === 'enterprise' ? 'active' : ''}`}
                        onClick={() => handleOAuthAccountTypeChange('enterprise')}
                        disabled={addStatus === 'loading'}
                      >
                        <Building2 size={13} />
                        <span>{t('accounts.oauth.clientEnterprise', '企业 / GCP (Vertex AI)')}</span>
                      </button>
                    </div>
                  </div>
                  <div className="codex-pending-oauth-draft antigravity-pending-oauth-draft">
                    <div className="oauth-link">
                      <label>{t('codex.pendingAuth.emailLabel', '待授权账号')}</label>
                      <div className="oauth-link-row oauth-manual-input">
                        <input
                          type="email"
                          value={pendingOAuthEmailInput}
                          onChange={(event) => {
                            setPendingOAuthEmailInput(event.target.value)
                            setPendingOAuthEmailError(null)
                          }}
                          placeholder={t('codex.pendingAuth.emailPlaceholder', '输入账号邮箱')}
                          readOnly={Boolean(pendingOAuthAccount)}
                          disabled={savingPendingOAuthAccount}
                        />
                        {pendingOAuthAccount ? (
                          <button type="button" className="btn btn-secondary icon-only" onClick={() => void copyAccountNoteValue('pendingEmail', pendingOAuthEmailInput)} aria-label={t('common.copy', '复制')}>
                            {accountNoteCopiedKey === 'pendingEmail' ? <Check size={14} /> : <Copy size={14} />}
                          </button>
                        ) : null}
                      </div>
                      {pendingOAuthEmailError ? <span className="codex-account-note-field-error">{pendingOAuthEmailError}</span> : null}
                    </div>
                    <button
                      type="button"
                      className={`codex-account-note-chip ${hasAntigravityAccountNoteFormDetails(oauthAccountNoteForm) ? 'has-note' : 'empty-note'}`}
                      onClick={openOAuthAccountNoteModal}
                      disabled={savingPendingOAuthAccount || addStatus === 'loading'}
                    >
                      <FileText size={12} />
                      <span>{hasAntigravityAccountNoteFormDetails(oauthAccountNoteForm) ? t('accounts.accountNote.short', '账号备注') : t('accounts.accountNote.addShort', '加备注')}</span>
                    </button>
                    {!pendingOAuthAccount ? (
                      <button type="button" className="btn btn-secondary btn-full" onClick={() => void handleSavePendingOAuthAccount()} disabled={savingPendingOAuthAccount || !pendingOAuthEmailInput.trim()}>
                        {savingPendingOAuthAccount ? <RefreshCw size={16} className="loading-spinner" /> : <FileText size={16} />}
                        {t('codex.pendingAuth.saveDraft', '保存待授权卡片')}
                      </button>
                    ) : null}
                  </div>
                  <div className="oauth-hint">
                    <Globe size={18} />
                    <span>
                      {oauthAccountType === 'enterprise'
                        ? t('accounts.oauth.enterpriseHint', '使用 GCP / Vertex AI 企业 OAuth 客户端完成授权，适用于开启 GCP 服务条款的企业账号。')
                        : t('accounts.oauth.hint')}
                    </span>
                  </div>
                  <div className="oauth-actions">
                    <button
                      className="btn btn-primary"
                      onClick={pendingOAuthAccount ? handlePendingOAuthStart : handleOAuthStart}
                      disabled={addStatus === 'loading'}
                    >
                      <Globe size={16} /> {t('accounts.oauth.start')}
                    </button>
                    <button
                      className="btn btn-secondary"
                      onClick={pendingOAuthAccount ? handlePendingOAuthComplete : handleOAuthComplete}
                      disabled={!oauthUrl || addStatus === 'loading'}
                    >
                      <Check size={16} /> {t('accounts.oauth.continue')}
                    </button>
                  </div>
                  <div className="oauth-link">
                    <label>{t('accounts.oauth.linkLabel')}</label>
                    <div className="oauth-link-row">
                      <input
                        type="text"
                        value={oauthUrl || t('accounts.oauth.generatingLink')}
                        readOnly
                      />
                      <button
                        className="btn btn-secondary icon-only"
                        onClick={handleCopyOauthUrl}
                        disabled={!oauthUrl}
                        title={t('common.copy')}
                      >
                        {oauthUrlCopied ? (
                          <Check size={14} />
                        ) : (
                          <Copy size={14} />
                        )}
                      </button>
                    </div>
                  </div>
                  <div className="oauth-link">
                    <label>{t('accounts.oauth.manualCodeLabel', '手动输入回调地址或授权码 (Code)')}</label>
                    <div className="oauth-link-row oauth-manual-input">
                      <input
                        type="text"
                        value={oauthCallbackInput}
                        onChange={(e) => setOauthCallbackInput(e.target.value)}
                        placeholder={t('accounts.oauth.manualCodePlaceholder', '粘贴完整回调地址 (http://localhost:.../oauth-callback?code=...) 或直接粘贴授权码 (4/0A...)')}
                      />
                      <button
                        className="btn btn-secondary"
                        onClick={handleSubmitOauthCallbackUrl}
                        disabled={!oauthCallbackInput.trim() || oauthCallbackSubmitting}
                      >
                        {oauthCallbackSubmitting ? (
                          <RefreshCw size={16} className="loading-spinner" />
                        ) : (
                          <Check size={16} />
                        )}{' '}
                        {t('accounts.oauth.continue')}
                      </button>
                    </div>
                  </div>
                  {oauthCallbackError && (
                    <div className="add-status error">
                      <CircleAlert size={16} />
                      <span>{oauthCallbackError}</span>
                    </div>
                  )}
                </div>
              )}

              {addTab === 'rt' && (
                <div className="add-panel">
                  <p className="add-panel-desc">
                    {t('accounts.rt.desc', '直接粘贴单个或多个 Google Refresh Token (1//...) 登录账号，支持个人版与企业 / GCP 账号自动识别。')}
                  </p>
                  <div className="antigravity-segmented-group">
                    <span className="antigravity-segmented-label">
                      {t('accounts.rt.clientModeLabel', 'Token 所属客户端')}
                    </span>
                    <div className="antigravity-segmented" role="tablist">
                      <button
                        type="button"
                        className={`antigravity-segmented-btn ${rtClientMode === 'auto' ? 'active' : ''}`}
                        onClick={() => setRtClientMode('auto')}
                        disabled={importing || addStatus === 'loading'}
                      >
                        <Sparkles size={13} />
                        <span>{t('accounts.rt.clientAuto', '自动识别')}</span>
                      </button>
                      <button
                        type="button"
                        className={`antigravity-segmented-btn ${rtClientMode === 'personal' ? 'active' : ''}`}
                        onClick={() => setRtClientMode('personal')}
                        disabled={importing || addStatus === 'loading'}
                      >
                        <User size={13} />
                        <span>{t('accounts.rt.clientPersonal', '个人账号')}</span>
                      </button>
                      <button
                        type="button"
                        className={`antigravity-segmented-btn ${rtClientMode === 'enterprise' ? 'active' : ''}`}
                        onClick={() => setRtClientMode('enterprise')}
                        disabled={importing || addStatus === 'loading'}
                      >
                        <Building2 size={13} />
                        <span>{t('accounts.rt.clientEnterprise', '企业 / GCP')}</span>
                      </button>
                    </div>
                  </div>

                  <div className="antigravity-rt-meta-row">
                    <div className="antigravity-rt-field">
                      <label>{t('accounts.rt.projectIdLabel', 'GCP Project ID（可选）')}</label>
                      <input
                        type="text"
                        value={rtProjectId}
                        onChange={(e) => setRtProjectId(e.target.value)}
                        placeholder={t('accounts.rt.projectIdPlaceholder', '企业版/自定义项目可填写')}
                        disabled={importing || addStatus === 'loading'}
                      />
                    </div>
                    <div className="antigravity-rt-field">
                      <label>{t('accounts.rt.noteLabel', '账号备注（可选）')}</label>
                      <input
                        type="text"
                        value={rtNote}
                        onChange={(e) => setRtNote(e.target.value)}
                        placeholder={t('accounts.rt.notePlaceholder', '为导入的账号添加统一备注')}
                        disabled={importing || addStatus === 'loading'}
                      />
                    </div>
                  </div>

                  <div className="antigravity-rt-detected-bar">
                    <span>{t('accounts.rt.inputLabel', 'Refresh Token 输入（支持单条 / 多行 / JSON / 混合文本）')}</span>
                    <span
                      className={`antigravity-rt-detected-pill ${rtInputSummary.tokens.length === 0 ? 'empty' : ''}`}
                    >
                      {rtInputSummary.tokens.length > 0
                        ? t('accounts.rt.detectedCount', {
                            count: rtInputSummary.tokens.length,
                            defaultValue: '已识别 {{count}} 个 RT',
                          })
                        : t('accounts.rt.detectedEmpty', '等待输入 1//...')}
                    </span>
                  </div>

                  <textarea
                    className="token-input"
                    placeholder={t(
                      'accounts.rt.placeholder',
                      '粘贴一个或多个以 1// 开头的 Refresh Token（每行一个，或直接粘贴含 refresh_token 的 JSON / 日志文本）',
                    )}
                    value={rtInput}
                    onChange={(e) => handleRtInputChange(e.target.value)}
                    rows={6}
                    disabled={importing || addStatus === 'loading'}
                  />

                  {rtFailures.length > 0 && (
                    <div className="antigravity-rt-failures">
                      {rtFailures.map((item, idx) => (
                        <div key={`${item.tokenPreview}-${idx}`} className="antigravity-rt-failure-item">
                          <span className="antigravity-rt-failure-token">{item.tokenPreview}</span>
                          <span className="antigravity-rt-failure-error">{item.error}</span>
                        </div>
                      ))}
                    </div>
                  )}

                  <div className="modal-actions">
                    {rtInput.trim() && (
                      <button
                        type="button"
                        className="btn btn-secondary"
                        onClick={handleClearRtInput}
                        disabled={importing || addStatus === 'loading'}
                      >
                        {t('common.clear', '清空')}
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleRtLogin}
                      disabled={importing || addStatus === 'loading' || rtInputSummary.tokens.length === 0}
                    >
                      {importing ? (
                        <RefreshCw size={14} className="loading-spinner" />
                      ) : (
                        <KeyRound size={14} />
                      )}{' '}
                      {rtInputSummary.tokens.length > 1
                        ? t('accounts.rt.batchLoginBtn', {
                            count: rtInputSummary.tokens.length,
                            defaultValue: '批量 RT 登录 ({{count}})',
                          })
                        : t('accounts.rt.loginBtn', 'RT 登录')}
                    </button>
                  </div>
                </div>
              )}

              {addTab === 'token' && (
                <div className="add-panel">
                  <p className="add-panel-desc">{t('accounts.token.desc')}</p>
                  <details className="token-format-collapse">
                    <summary className="token-format-collapse-summary">
                      {t('messages.example', 'Example')}
                    </summary>
                    <div className="token-format">
                      <p className="token-format-required">{t('accounts.token.desc')}</p>
                      <div className="token-format-group">
                        <div className="token-format-label">{`${t('messages.example', 'Example')} 1`}</div>
                        <pre className="token-format-code">{ANTIGRAVITY_TOKEN_SINGLE_EXAMPLE}</pre>
                      </div>
                      <div className="token-format-group">
                        <div className="token-format-label">{`${t('messages.example', 'Example')} 2`}</div>
                        <pre className="token-format-code">{ANTIGRAVITY_TOKEN_BATCH_EXAMPLE}</pre>
                      </div>
                    </div>
                  </details>
                  <textarea
                    className="token-input"
                    placeholder={t('accounts.token.placeholder')}
                    value={tokenInput}
                    onChange={(e) => setTokenInput(e.target.value)}
                    rows={6}
                  />
                  <div className="modal-actions">
                    <button
                      className="btn btn-primary"
                      onClick={handleTokenImport}
                      disabled={importing || addStatus === 'loading'}
                    >
                      <KeyRound size={14} /> {t('accounts.token.importStart')}
                    </button>
                  </div>
                </div>
              )}

              {addTab === 'import' && (
                <div className="add-panel">
                  <div className="import-options">
                    <button
                      className="import-option featured"
                      onClick={handleImportFromAllLocalSources}
                      disabled={importing || addStatus === 'loading'}
                    >
                      <div className="import-option-icon">
                        <Sparkles size={20} />
                      </div>
                      <div className="import-option-content">
                        <div className="import-option-title">
                          {t('modals.import.allLocal', '一键扫描本机全部登录态')}
                        </div>
                        <div className="import-option-desc">
                          {t(
                            'modals.import.allLocalDesc',
                            '自动检测 Antigravity Tools / Antigravity-Manager、CC Switch、VS Code 扩展、系统凭据、Antigravity CLI (agy)、ACP 插件及全部 IDE / 桌面端与多开实例数据库并去重导入',
                          )}
                        </div>
                      </div>
                    </button>

                    <button
                      className="import-option"
                      onClick={handleImportFromExtension}
                      disabled={importing || addStatus === 'loading'}
                    >
                      <div className="import-option-icon">
                        <Plug size={20} />
                      </div>
                      <div className="import-option-content">
                        <div className="import-option-title">
                          {t('modals.import.fromExtension')}
                        </div>
                        <div className="import-option-desc">
                          {t('modals.import.syncBadge')}
                        </div>
                      </div>
                    </button>

                    {ANTIGRAVITY_DESKTOP_CLIENTS.map((target) => (
                      <button
                        key={target}
                        className="import-option"
                        onClick={() => void handleImportFromLocal(target)}
                        disabled={importing || addStatus === 'loading'}
                      >
                        <div className="import-option-icon">
                          <Database size={20} />
                        </div>
                        <div className="import-option-content">
                          <div className="import-option-title">
                            {t('modals.import.fromLocalApp')}
                          </div>
                          <div className="import-option-desc">
                            {t('modals.import.localAppDesc', {
                              appName: ANTIGRAVITY_CLIENT_LABELS[target],
                            })}
                          </div>
                        </div>
                      </button>
                    ))}

                    <button
                      className="import-option"
                      onClick={handleImportFromCustomDb}
                      disabled={importing || addStatus === 'loading'}
                    >
                      <div className="import-option-icon">
                        <HardDrive size={20} />
                      </div>
                      <div className="import-option-content">
                        <div className="import-option-title">
                          {t('modals.import.customDb', '从自定义数据库 (state.vscdb) 导入')}
                        </div>
                        <div className="import-option-desc">
                          {t(
                            'modals.import.customDbDesc',
                            '手动选择任意 Antigravity state.vscdb 文件（兼容新版 unified 与旧版 jetski 格式）',
                          )}
                        </div>
                      </div>
                    </button>

                    <button
                      className="import-option"
                      onClick={handleImportFromTools}
                      disabled={importing || addStatus === 'loading'}
                    >
                      <div className="import-option-icon">
                        <Rocket size={20} />
                      </div>
                      <div className="import-option-content">
                        <div className="import-option-title">
                          {t('modals.import.tools')}
                        </div>
                        <div className="import-option-desc">
                          {t('modals.import.toolsDescAll', '从 ~/.antigravity_tools/ (含 Antigravity-Manager) 与 ~/.antigravity-agent/ (V1) 迁移账号')}
                        </div>
                      </div>
                    </button>

                    <button
                      className="import-option"
                      onClick={handleImportFromFiles}
                      disabled={importing || addStatus === 'loading'}
                    >
                      <div className="import-option-icon">
                        <FileUp size={20} />
                      </div>
                      <div className="import-option-content">
                        <div className="import-option-title">
                          {t('modals.import.fromFiles')}
                        </div>
                        <div className="import-option-desc">
                          {t('modals.import.fromFilesDesc')}
                        </div>
                      </div>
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

      <ExportJsonModal
        isOpen={exportModal.showModal}
        title={exportFormat === 'rt' ? `${t('accounts.export')} RT` : `${t('accounts.export')} JSON`}
        jsonContent={exportModal.jsonContent}
        maskPreviewContent={exportFormat === 'rt' ? maskAntigravityRtPreviewContent : undefined}
        errorMessage={
          exportFormat === 'rt' && exportSummary.exportedCount === 0
            ? t(
                'accounts.exportFormat.rtEmpty',
                '所选账号均缺少有效的 Refresh Token（例如待授权账号），无法生成 RT 导出内容。',
              )
            : undefined
        }
        errorScrollKey={exportFormat}
        hidden={exportModal.hidden}
        copied={exportModal.copied}
        saving={exportModal.saving}
        savedPath={exportModal.savedPath}
        canOpenSavedDirectory={exportModal.canOpenSavedDirectory}
        pathCopied={exportModal.pathCopied}
        toolbarContent={
          <>
            <span className="export-json-toolbar-label">
              {t('accounts.exportFormat.label', '导出格式')}
            </span>
            <div className="export-json-toolbar-dropdown">
              <SingleSelectFilterDropdown
                value={exportFormat}
                options={exportFormatOptions}
                ariaLabel={t('accounts.exportFormat.label', '导出格式')}
                onChange={(value) => handleExportFormatChange(value as AntigravityExportFormat)}
              />
            </div>
            {exportFormat === 'json' ? (
              <>
                <label className="export-json-sensitive-toggle" title={t('accounts.accountNote.exportSensitiveToggleHint', '控制导出 JSON 是否包含 2FA 秘钥、密码、手机号和邮件地址。')}>
                  <input
                    type="checkbox"
                    checked={includeExportSensitiveNotes}
                    onChange={(event) => handleToggleExportSensitiveNotes(event.target.checked)}
                  />
                  <span className="export-json-sensitive-switch" />
                  <span>{includeExportSensitiveNotes ? t('accounts.accountNote.exportSensitiveIncluded', '包含敏感备注') : t('accounts.accountNote.exportSensitiveExcluded', '已排除敏感备注')}</span>
                  <Info size={14} />
                </label>
                {includeExportSensitiveNotes ? (
                  <div className="export-json-sensitive-notice">
                    <Info size={14} />
                    <span>{t('accounts.accountNote.exportSensitiveNotice', '导出内容包含 2FA 秘钥、密码、手机号或邮件地址，请只保存到可信位置。')}</span>
                  </div>
                ) : null}
              </>
            ) : exportSummary.exportedCount > 0 ? (
              exportSummary.skippedNoRtCount > 0 ? (
                <div className="export-json-sensitive-notice">
                  <Info size={14} />
                  <span>
                    {t('accounts.exportFormat.rtSummaryWithSkipped', {
                      count: exportSummary.exportedCount,
                      skipped: exportSummary.skippedNoRtCount,
                      defaultValue: '已提取 {{count}} 条 RT（每行一个，.txt），跳过 {{skipped}} 个无 Refresh Token 的账号。',
                    })}
                  </span>
                </div>
              ) : (
                <div className="export-json-rt-hint">
                  <Info size={14} />
                  <span>
                    {t('accounts.exportFormat.rtSummary', {
                      count: exportSummary.exportedCount,
                      defaultValue: '共 {{count}} 条 RT（每行一个），可直接复制或保存为 .txt 文件。',
                    })}
                  </span>
                </div>
              )
            ) : null}
          </>
        }
        onClose={handleCloseExportModal}
        onToggleHidden={exportModal.toggleHidden}
        onCopyJson={exportModal.copyJson}
        onSaveJson={exportModal.saveJson}
        onOpenSavedDirectory={exportModal.openSavedDirectory}
        onCopySavedPath={exportModal.copySavedPath}
      />

      {showCustomSortModal && (
        <div className="modal-overlay">
          <div
            className="modal codex-custom-sort-modal"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="modal-header">
              <div>
                <h2>
                  {t('common.shared.sort.customModalTitle')}
                </h2>
                <p className="codex-custom-sort-modal-desc">
                  {t('common.shared.sort.customModalDesc')}
                </p>
              </div>
              <button
                className="modal-close"
                onClick={() => setShowCustomSortModal(false)}
                aria-label={t('common.close', '关闭')}
              >
                <X />
              </button>
            </div>
            <div className="modal-body">
              <div
                className={`codex-custom-sort-list ${
                  draggedCustomSortAccountId ? 'is-sorting' : ''
                }`}
                onMouseUp={stopCustomSortDragging}
                onMouseLeave={stopCustomSortDragging}
              >
                {customSortAccounts.map((account, index) => {
                  const isCurrent = currentAccount?.id === account.id
                  const tierBadge = getAntigravityTierBadge(account.quota)
                  const quotaDisplayItems = getQuotaDisplayItems(account)
                  const rowClass = [
                    'codex-custom-sort-row',
                    draggedCustomSortAccountId === account.id
                      ? 'is-dragging'
                      : '',
                    draggedCustomSortAccountId &&
                    draggedCustomSortAccountId !== account.id
                      ? 'is-drop-candidate'
                      : '',
                    draggedCustomSortAccountId &&
                    draggedCustomSortAccountId !== account.id &&
                    customSortDropTargetId === account.id
                      ? 'is-drop-target'
                      : '',
                  ]
                    .join(' ')
                    .trim()

                  return (
                    <div
                      key={account.id}
                      className={rowClass}
                      onMouseEnter={() =>
                        handleCustomSortDragMove(account.id)
                      }
                    >
                      <div className="codex-custom-sort-row-main">
                        <button
                          type="button"
                          className="codex-custom-sort-drag-handle"
                          onMouseDown={(event) =>
                            handleCustomSortDragStart(event, account.id)
                          }
                          title={t(
                            'common.shared.sort.dragToReorder',
                            '拖拽排序'
                          )}
                          aria-label={t(
                            'common.shared.sort.dragToReorder',
                            '拖拽排序'
                          )}
                        >
                          <GripVertical size={16} />
                        </button>
                        <span className="codex-custom-sort-index">
                          {index + 1}
                        </span>
                        <div className="codex-custom-sort-account">
                          <div className="codex-custom-sort-account-title">
                            <span
                              title={maskAccountText(account.email)}
                            >
                              {maskAccountText(account.email)}
                            </span>
                            {isCurrent && (
                              <span className="mini-tag current">
                                {t('accounts.status.current', '当前')}
                              </span>
                            )}
                            <span
                              className={`tier-badge ${tierBadge.className}`}
                            >
                              {tierBadge.label}
                            </span>
                          </div>
                          <div className="codex-custom-sort-quota-line">
                            {quotaDisplayItems.length > 0 ? (
                              quotaDisplayItems.slice(0, 2).map((item) => (
                                <span
                                  key={`${account.id}-${item.key}`}
                                  className="codex-custom-sort-quota"
                                  title={item.stale ? t('common.shared.quota.cachedRefreshFailed') : undefined}
                                >
                                  <span>{item.label}:</span>
                                  <strong className={getQuotaClass(item.percentage)}>
                                    {item.percentage}%
                                  </strong>
                                </span>
                              ))
                            ) : (
                              <span className="codex-custom-sort-quota-empty">
                                {t('common.shared.quota.noData', '暂无配额数据')}
                              </span>
                            )}
                          </div>
                        </div>
                      </div>
                      <div className="codex-custom-sort-row-actions">
                        <button
                          type="button"
                          className="folder-icon-btn"
                          onClick={() =>
                            moveCustomSortAccount(account.id, 'up')
                          }
                          disabled={index === 0}
                          title={t('common.shared.sort.moveUp', '上移')}
                          aria-label={t('common.shared.sort.moveUp', '上移')}
                        >
                          <ArrowUp size={14} />
                        </button>
                        <button
                          type="button"
                          className="folder-icon-btn"
                          onClick={() =>
                            moveCustomSortAccount(account.id, 'down')
                          }
                          disabled={index === customSortAccounts.length - 1}
                          title={t('common.shared.sort.moveDown', '下移')}
                          aria-label={t(
                            'common.shared.sort.moveDown',
                            '下移'
                          )}
                        >
                          <ArrowDown size={14} />
                        </button>
                      </div>
                    </div>
                  )
                })}
              </div>
            </div>
            <div className="modal-footer">
              <button
                className="btn btn-secondary"
                onClick={resetCustomSortOrder}
              >
                <RotateCw size={14} />
                {t('common.shared.sort.customReset')}
              </button>
              <button
                className="btn btn-primary"
                onClick={() => setShowCustomSortModal(false)}
              >
                {t('common.confirm', '确认')}
              </button>
            </div>
          </div>
        </div>
      )}

      {antigravitySeamlessSwitchUnlocked && showSwitchHistoryModal && (
        <div
          className="modal-overlay"
        >
          <div className="modal modal-lg" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('accounts.switchHistory.title', '切换记录')}</h2>
              <button
                className="modal-close"
                onClick={() => {
                  if (switchHistoryClearing || switchHistoryClearConfirmOpen) return
                  setShowSwitchHistoryModal(false)
                  setSwitchHistoryClearConfirmOpen(false)
                }}
                aria-label={t('common.close', '关闭')}
              >
                <X />
              </button>
            </div>
            <div className="modal-body">
              {switchHistoryMigrating && <p role="status">{t('common.historyRestoring')}</p>}
              {switchHistoryError && (
                <div role="alert">
                  <p>{t('accounts.switchHistory.loadFailed', {
                    error: switchHistoryError === LOCAL_HISTORY_TIMEOUT ? t('common.dataQueryBusy') : switchHistoryError,
                  })}</p>
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => refreshSwitchHistory(true)}>
                    {t('common.retry')}
                  </button>
                </div>
              )}
              {switchHistoryLoading && switchHistory.length === 0 ? (
                <div className="empty-state">
                  <div className="loading-spinner" style={{ width: 28, height: 28 }} />
                </div>
              ) : switchHistory.length === 0 ? (
                !switchHistoryMigrating && !switchHistoryError && (
                  <div className="empty-state" style={{ minHeight: 180 }}>
                    <p>{t('accounts.switchHistory.empty', '暂无切换记录')}</p>
                  </div>
                )
              ) : (
                <div style={{ maxHeight: 420, overflowY: 'auto', display: 'grid', gap: 10 }}>
                  {switchHistory.map((item) => (
                    <div
                      key={item.id}
                      style={{
                        border: '1px solid var(--border)',
                        borderRadius: 10,
                        padding: '10px 12px',
                        display: 'grid',
                        gap: 6,
                      }}
                    >
                      <div
                        style={{
                          display: 'flex',
                          justifyContent: 'space-between',
                          alignItems: 'center',
                          gap: 12,
                        }}
                      >
                        <div style={{ fontSize: 13, color: 'var(--text-secondary)' }}>
                          {new Date(item.timestamp).toLocaleString(locale)}
                        </div>
                        <div
                          style={{
                            fontSize: 12,
                            color: item.success ? 'var(--success, #10b981)' : 'var(--danger, #ef4444)',
                          }}
                        >
                          {item.success
                            ? t('accounts.switchHistory.success', '成功')
                            : t('accounts.switchHistory.failed', '失败')}
                        </div>
                      </div>
                      <div style={{ fontWeight: 600, fontSize: 14 }}>
                        {t('accounts.switchHistory.target', {
                          email: maskAccountText(item.targetEmail) || item.targetEmail || '-',
                          defaultValue: '目标账号：{{email}}',
                        })}
                      </div>
                      <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                        {t('accounts.switchHistory.trigger', {
                          trigger: formatSwitchHistoryTrigger(item.triggerType),
                          defaultValue: '触发方式：{{trigger}}',
                        })}
                      </div>
                      <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                        {t('accounts.switchHistory.origin', {
                          origin: formatSwitchHistoryOrigin(item.triggerSource),
                          defaultValue: '触发端：{{origin}}',
                        })}
                      </div>
                      {item.triggerType === 'auto' && (
                        <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                          {t('accounts.switchHistory.autoReasonLabel', {
                            reason: formatSwitchHistoryAutoReason(item.autoSwitchReason),
                            defaultValue: '自动原因：{{reason}}',
                          })}
                        </div>
                      )}
                      <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                        {t('accounts.switchHistory.stageResult', {
                          local: item.localOk
                            ? t('accounts.switchHistory.success', '成功')
                            : t('accounts.switchHistory.failed', '失败'),
                          seamless: item.seamlessOk
                            ? t('accounts.switchHistory.success', '成功')
                            : t('accounts.switchHistory.failed', '失败'),
                          defaultValue: '本地：{{local}} / 无感：{{seamless}}',
                        })}
                      </div>
                      <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                        {t('accounts.switchHistory.duration', {
                          total: item.totalDurationMs,
                          local: item.localDurationMs,
                          seamless: item.seamlessDurationMs ?? 0,
                          defaultValue: '耗时：总 {{total}}ms，本地 {{local}}ms，无感 {{seamless}}ms',
                        })}
                      </div>
                      {!item.success && (
                        <div style={{ fontSize: 12, color: 'var(--danger, #ef4444)' }}>
                          {t('accounts.switchHistory.error', {
                            stage: formatSwitchHistoryStage(item.errorStage),
                            code: item.errorCode || '-',
                            message: item.errorMessage || '-',
                            defaultValue: '失败阶段：{{stage}}（{{code}}）{{message}}',
                          })}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </div>
            <div className="modal-footer">
              <button
                className="btn btn-secondary"
                onClick={() => {
                  setShowSwitchHistoryModal(false)
                  setSwitchHistoryClearConfirmOpen(false)
                }}
                disabled={switchHistoryClearing}
              >
                {t('common.close', '关闭')}
              </button>
              <button
                className="btn btn-danger"
                onClick={handleClearSwitchHistory}
                disabled={switchHistoryClearing || switchHistoryLoading || switchHistory.length === 0}
              >
                {switchHistoryClearing
                  ? t('common.loading', '加载中...')
                  : t('accounts.switchHistory.clear', '清空记录')}
              </button>
            </div>
          </div>
        </div>
      )}

      {antigravitySeamlessSwitchUnlocked && showSwitchHistoryModal && switchHistoryClearConfirmOpen && (
        <div
          className="modal-overlay"
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('common.confirm')}</h2>
              <button
                className="modal-close"
                onClick={() => {
                  if (switchHistoryClearing) return
                  setSwitchHistoryClearConfirmOpen(false)
                }}
                aria-label={t('common.close', '关闭')}
              >
                <X />
              </button>
            </div>
            <div className="modal-body">
              <p>{t('accounts.switchHistory.clearConfirm', '确定清空全部切换记录吗？')}</p>
            </div>
            <div className="modal-footer">
              <button
                className="btn btn-secondary"
                onClick={() => setSwitchHistoryClearConfirmOpen(false)}
                disabled={switchHistoryClearing}
              >
                {t('common.cancel')}
              </button>
              <button
                className="btn btn-danger"
                onClick={confirmClearSwitchHistory}
                disabled={switchHistoryClearing}
              >
                {switchHistoryClearing
                  ? t('common.loading', '加载中...')
                  : t('accounts.switchHistory.clear', '清空记录')}
              </button>
            </div>
          </div>
        </div>
      )}

      {deleteConfirm && (
        <div
          className="modal-overlay"
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('common.confirm')}</h2>
              <button
                className="modal-close"
                onClick={() => {
                  if (deleting) return
                  setDeleteConfirm(null)
                  setDeleteConfirmError(null)
                }}
                aria-label={t('common.close', '关闭')}
              >
                <X />
              </button>
            </div>
            <div className="modal-body">
              <ModalErrorMessage message={deleteConfirmError} scrollKey={deleteConfirmErrorScrollKey} />
              <p>{deleteConfirm.message}</p>
            </div>
            <div className="modal-footer">
              <button
                className="btn btn-secondary"
                onClick={() => {
                  setDeleteConfirm(null)
                  setDeleteConfirmError(null)
                }}
                disabled={deleting}
              >
                {t('common.cancel')}
              </button>
              <button
                className="btn btn-danger"
                onClick={confirmDelete}
                disabled={deleting}
              >
                {t('common.confirm')}
              </button>
            </div>
          </div>
        </div>
      )}

      {tagDeleteConfirm && (
        <div
          className="modal-overlay"
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <h2>{t('common.confirm')}</h2>
              <button
                className="modal-close"
                onClick={() => {
                  if (deletingTag) return
                  setTagDeleteConfirm(null)
                  setTagDeleteConfirmError(null)
                }}
                aria-label={t('common.close', '关闭')}
              >
                <X />
              </button>
            </div>
            <div className="modal-body">
              <ModalErrorMessage message={tagDeleteConfirmError} scrollKey={tagDeleteConfirmErrorScrollKey} />
              <p>
                {t('accounts.confirmDeleteTag', {
                  tag: tagDeleteConfirm.tag,
                  count: tagDeleteConfirm.count,
                  defaultValue: '确认删除标签 "{{tag}}" 吗？该标签将从 {{count}} 个账号中移除。',
                })}
              </p>
            </div>
            <div className="modal-footer">
              <button
                className="btn btn-secondary"
                onClick={() => {
                  setTagDeleteConfirm(null)
                  setTagDeleteConfirmError(null)
                }}
                disabled={deletingTag}
              >
                {t('common.cancel')}
              </button>
              <button
                className="btn btn-danger"
                onClick={confirmDeleteTag}
                disabled={deletingTag}
              >
                {deletingTag ? t('common.processing', '处理中...') : t('common.confirm')}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Quota Details Modal */}
      {showQuotaModal &&
        (() => {
          const account = accounts.find((a) => a.id === showQuotaModal)
          if (!account) return null
          const tierBadge = getAntigravityTierBadge(account.quota)
          const tierClass =
            tierBadge.tier === 'PRO' || tierBadge.tier === 'ULTRA'
              ? 'pill-success'
              : 'pill-secondary'

          return (
            <div
              className="modal-overlay"
            >
              <div
                className="modal modal-lg"
                onClick={(e) => e.stopPropagation()}
              >
                <div className="modal-header">
                  <h2>{t('modals.quota.title')}</h2>
                  <div className="badges">
                    <span className={`pill ${tierClass}`}>{tierBadge.label}</span>
                  </div>
                  <button
                    className="modal-close"
                    onClick={() => setShowQuotaModal(null)}
                    aria-label={t('common.close')}
                  >
                    <X size={20} />
                  </button>
                </div>
                <div className="modal-body">
                  {(() => {
                    const quotaDisplayItems = getQuotaDisplayItems(account)
                    if (quotaDisplayItems.length === 0) {
                      return (
                        <div className="empty-state-small">
                          {t('overview.noQuotaData')}
                        </div>
                      )
                    }
                    return (
                      <div className="quota-list">
                        {quotaDisplayItems.map((item) => (
                          <div key={item.key} className="quota-card">
                            <h4>{item.label}</h4>
                            <div className="quota-value-row">
                              <span
                                className={`quota-value ${getQuotaClass(item.percentage)}`}
                              >
                                {item.percentage}%
                              </span>
                            </div>
                            <div className="quota-bar">
                              <div
                                className={`quota-fill ${getQuotaClass(item.percentage)}`}
                                style={{
                                  width: `${Math.min(100, item.percentage)}%`
                                }}
                              ></div>
                            </div>
                            <div className="quota-reset-info">
                              {item.stale && <p>{t('common.shared.quota.cachedRefreshFailed')}</p>}
                              <p>
                                <strong>{t('modals.quota.resetTime')}:</strong>{' '}
                                {formatResetTimeDisplay(item.resetTime, t)}
                              </p>
                            </div>
                          </div>
                        ))}
                      </div>
                    )
                  })()}

                </div>
                <div className="modal-footer">
                  <button
                    className="btn btn-secondary"
                    onClick={() => setShowQuotaModal(null)}
                  >
                    {t('common.close')}
                  </button>
                  <button
                    className="btn btn-primary"
                    onClick={() => {
                      handleRefresh(account.id)
                    }}
                  >
                    {refreshing.has(account.id) ? (
                      <div className="loading-spinner small" />
                    ) : (
                      <RefreshCw size={16} />
                    )}
                    {t('common.refresh')}
                  </button>
                </div>
              </div>
            </div>
          )
        })()}

      {/* Error Details Modal */}
      {showErrorModal &&
        (() => {
          const account = accounts.find((a) => a.id === showErrorModal)
          if (!account) return null
          const errorInfo = account.quota_error

          return (
            <div
              className="modal-overlay"
            >
              <div
                className="modal modal-lg"
                onClick={(e) => e.stopPropagation()}
              >
                <div className="modal-header">
                  <h2>{t('modals.errors.title')}</h2>
                  <button
                    className="modal-close"
                    onClick={() => setShowErrorModal(null)}
                    aria-label={t('common.close')}
                  >
                    <X size={20} />
                  </button>
                </div>
                <div className="modal-body">
                  {!errorInfo?.message ? (
                    <div className="empty-state-small">
                      {t('modals.errors.empty')}
                    </div>
                  ) : (
                    <div className="error-detail">
                      <div className="error-detail-meta">
                        <span>
                          {t('modals.errors.account')}: {maskAccountText(account.email)}
                        </span>
                        {errorInfo.code && (
                          <span>
                            {t('modals.errors.code')}: {errorInfo.code}
                          </span>
                        )}
                        {errorInfo.timestamp && (
                          <span>
                            {t('modals.errors.time')}:{' '}
                            {formatDate(errorInfo.timestamp)}
                          </span>
                        )}
                      </div>
                      <div className="error-detail-message">
                        {renderErrorMessage(errorInfo.message)}
                      </div>
                    </div>
                  )}

                </div>
                <div className="modal-footer">
                  <button
                    className="btn btn-secondary"
                    onClick={() => setShowErrorModal(null)}
                  >
                    {t('common.close')}
                  </button>
                </div>
              </div>
            </div>
          )
        })()}

      {/* Verification Error Modal (verification_required / tos_violation) */}
      {showVerificationErrorModal &&
        (() => {
          const account = accounts.find((a) => a.id === showVerificationErrorModal)
          if (!account) return null
          const vReason = account.disabled_reason || verificationStatusMap[account.id]
          const vDetail = verificationDetailMap[account.id]
          const isTos = vReason === 'tos_violation'
          const title = isTos
            ? t('wakeup.errorUi.tosViolationTitle', 'TOS 违规')
            : t('wakeup.errorUi.verificationRequiredTitle', '需要验证')

          const validationUrl = resolveValidationUrl(account)
          const lastMessage = vDetail?.lastMessage || account.quota_error?.message
          const lastErrorCode = vDetail?.lastErrorCode || account.quota_error?.code

          const openLink = async (url: string) => {
            try {
              await openUrl(url)
            } catch {
              window.open(url, '_blank', 'noopener,noreferrer')
            }
          }

          return (
            <div
              className="modal-overlay"
            >
              <div
                className="modal modal-lg"
                onClick={(e) => e.stopPropagation()}
              >
                <div className="modal-header">
                  <h2>{title}</h2>
                  <button
                    className="modal-close"
                    onClick={() => setShowVerificationErrorModal(null)}
                    aria-label={t('common.close')}
                  >
                    <X size={20} />
                  </button>
                </div>
                <div className="modal-body">
                  <div className="error-detail">
                    <div className="error-detail-meta">
                      <span>{t('modals.errors.account')}: {maskAccountText(account.email)}</span>
                      {lastErrorCode && (
                        <span>{t('wakeup.errorUi.errorCode', { code: lastErrorCode })}</span>
                      )}
                    </div>
                    {lastMessage && (
                      <div className="error-detail-message" style={{ marginTop: 12 }}>
                        {lastMessage}
                      </div>
                    )}
                  </div>
                  {!lastMessage && !validationUrl && (
                    <div className="empty-state-small" style={{ marginTop: 12 }}>
                      {t('modals.errors.empty', '暂无验证详情')}
                    </div>
                  )}

                  {/* Action buttons based on error type */}
                </div>
                <div className="modal-footer" style={{ gap: 8, flexWrap: 'wrap' }}>
                  {!isTos && validationUrl && (
                    <>
                      <button
                        className="btn btn-warning"
                        onClick={() => openLink(validationUrl)}
                      >
                        <ExternalLink size={14} />
                        {t('wakeup.errorUi.completeVerification', '立即验证')}
                      </button>
                      <button
                        className="btn btn-secondary"
                        onClick={() => handleCopyValidationUrl(account.id, validationUrl)}
                      >
                        {copiedValidationUrlAccountId === account.id ? <Check size={14} /> : <Copy size={14} />}
                        {copiedValidationUrlAccountId === account.id
                          ? t('common.copied', '已复制')
                          : t('wakeup.errorUi.copyValidationUrl', '复制验证地址')}
                      </button>
                    </>
                  )}
                  {isTos && vDetail?.appealUrl && (
                    <>
                      <button
                        className="btn btn-primary"
                        onClick={() => openLink(vDetail.appealUrl!)}
                      >
                        <ExternalLink size={14} />
                        {t('wakeup.errorUi.submitAppeal', '立即提交保证书')}
                      </button>
                      <button
                        className="btn btn-secondary"
                        onClick={() => handleCopyValidationUrl(account.id, vDetail.appealUrl!)}
                      >
                        {copiedValidationUrlAccountId === account.id ? <Check size={14} /> : <Copy size={14} />}
                        {copiedValidationUrlAccountId === account.id
                          ? t('common.copied', '已复制')
                          : t('wakeup.errorUi.copyAppealUrl', '复制链接')}
                      </button>
                    </>
                  )}
                  <button
                    className="btn btn-secondary"
                    onClick={() => setShowVerificationErrorModal(null)}
                  >
                    {t('common.close')}
                  </button>
                </div>
              </div>
            </div>
          )
        })()}

      {/* 标签编辑弹窗 */}
      <TagEditModal
        isOpen={!!showTagModal}
        initialTags={accounts.find((acc) => acc.id === showTagModal)?.tags || []}
        initialNotes={accounts.find((acc) => acc.id === showTagModal)?.notes ?? ''}
        availableTags={availableTags}
        onClose={() => setShowTagModal(null)}
        onSave={handleSaveTags}
      />

      {(editingAccountNoteId || oauthAccountNoteMode) && createPortal(
        <div className="modal-overlay">
          <div
            className="modal antigravity-account-note-modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="antigravity-account-note-title"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="modal-header">
              <h2 id="antigravity-account-note-title">
                {t('accounts.accountNote.title', '账号备注')}
              </h2>
              <button
                type="button"
                className="modal-close"
                onClick={closeAccountNoteModal}
                disabled={savingAccountNote}
                aria-label={t('common.close', '关闭')}
              >
                <X size={18} />
              </button>
            </div>
            <div className="modal-body antigravity-account-note-body">
              <ModalErrorMessage
                message={accountNoteError}
                scrollKey={accountNoteErrorScrollKey}
              />
              {accountNoteReadStatus === 'loading' && <p role="status">{t('common.loading')}</p>}
              {accountNoteReadStatus === 'ready' && <>
              <p className="antigravity-account-note-desc">
                {t('accounts.accountNote.desc', {
                  account: maskAccountText(activeAccountNoteEmail),
                  defaultValue: '给 {{account}} 填写密码、2FA、邮件地址、手机号和其他备注。',
                })}
              </p>
              <div className="codex-account-note-field">
                <span>{t('common.shared.columns.email', '邮箱')}</span>
                <div className="codex-account-note-readonly-row">
                  {oauthAccountNoteMode && !pendingOAuthAccount ? (
                    <input
                      className="codex-account-note-input"
                      type="email"
                      value={pendingOAuthEmailInput}
                      onChange={(event) => {
                        setPendingOAuthEmailInput(event.target.value)
                        setPendingOAuthEmailError(null)
                      }}
                      placeholder={t('codex.pendingAuth.emailPlaceholder', '输入账号邮箱')}
                      disabled={savingAccountNote}
                    />
                  ) : (
                    <span className={`codex-account-note-readonly-value ${activeAccountNoteEmail ? '' : 'is-empty'}`} title={activeAccountNoteEmail}>
                      {activeAccountNoteEmail || '-'}
                    </span>
                  )}
                  <button type="button" className="codex-account-note-icon-btn" onClick={() => void copyAccountNoteValue('email', activeAccountNoteEmail)} disabled={savingAccountNote || !activeAccountNoteEmail} aria-label={t('common.copy', '复制')}>
                    {accountNoteCopiedKey === 'email' ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                </div>
                {pendingOAuthEmailError ? <span className="codex-account-note-field-error">{pendingOAuthEmailError}</span> : null}
              </div>
              <label className="codex-account-note-field">
                <span>{t('accounts.accountNote.passwordLabel', '账号密码')}</span>
                <div className="codex-account-note-input-row">
                  <input
                    className="codex-account-note-input"
                    type={accountNotePasswordVisible ? 'text' : 'password'}
                    value={activeAccountNoteForm.accountPassword}
                    onChange={(event) => updateEditingAccountNoteForm({ accountPassword: event.target.value })}
                    placeholder={t('accounts.accountNote.passwordPlaceholder', '登录密码或临时密码')}
                    disabled={savingAccountNote}
                    autoFocus
                  />
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => setAccountNotePasswordVisible((value) => !value)}
                    disabled={savingAccountNote}
                    aria-label={accountNotePasswordVisible ? t('accounts.accountNote.hide', '隐藏') : t('accounts.accountNote.show', '显示')}
                  >
                    {accountNotePasswordVisible ? <EyeOff size={14} /> : <Eye size={14} />}
                  </button>
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => void copyAccountNoteValue('password', activeAccountNoteForm.accountPassword)}
                    disabled={savingAccountNote || !activeAccountNoteForm.accountPassword.trim()}
                    aria-label={t('common.copy', '复制')}
                  >
                    {accountNoteCopiedKey === 'password' ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                </div>
              </label>
              <label className="codex-account-note-field">
                <span>{t('accounts.accountNote.twoFactorSecretLabel', '2FA 秘钥')}</span>
                <div className="codex-account-note-input-row">
                  <input
                    className={`codex-account-note-input ${accountNoteFieldError ? 'has-error' : ''}`}
                    type={accountNoteSecretVisible ? 'text' : 'password'}
                    value={activeAccountNoteForm.twoFactorSecret}
                    onChange={(event) => updateEditingAccountNoteForm({ twoFactorSecret: event.target.value })}
                    placeholder={t('accounts.accountNote.twoFactorSecretPlaceholder', 'Base32 secret 或 otpauth:// 链接')}
                    disabled={savingAccountNote}
                  />
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => {
                      setSavedMfaRecords(loadSavedMfaRecords())
                      setAccountNoteMfaPickerOpen((value) => !value)
                    }}
                    disabled={savingAccountNote || savedMfaRecords.length === 0}
                    aria-label={t('mfaQuick.selectLabel', '选择 2FA 秘钥')}
                  >
                    <ChevronDown size={14} />
                  </button>
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => setAccountNoteSecretVisible((value) => !value)}
                    disabled={savingAccountNote}
                    aria-label={accountNoteSecretVisible ? t('accounts.accountNote.hide', '隐藏') : t('accounts.accountNote.show', '显示')}
                  >
                    {accountNoteSecretVisible ? <EyeOff size={14} /> : <Eye size={14} />}
                  </button>
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => void copyAccountNoteValue('twoFactorSecret', activeAccountNoteForm.twoFactorSecret)}
                    disabled={savingAccountNote || !activeAccountNoteForm.twoFactorSecret.trim()}
                    aria-label={t('common.copy', '复制')}
                  >
                    {accountNoteCopiedKey === 'twoFactorSecret' ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                </div>
                {accountNoteMfaPickerOpen && savedMfaRecords.length > 0 ? (
                  <div className="codex-account-note-mfa-picker" role="listbox">
                    {savedMfaRecords.map((record) => (
                      <button
                        key={record.id}
                        type="button"
                        className={`codex-account-note-mfa-option ${record.secret.trim() === activeAccountNoteForm.twoFactorSecret.trim() ? 'is-selected' : ''}`}
                        onClick={() => {
                          updateEditingAccountNoteForm({ twoFactorSecret: record.secret })
                          setAccountNoteMfaPickerOpen(false)
                        }}
                      >
                        <span className="codex-account-note-mfa-option__main">
                          <strong>{formatMfaRecordOption(record, t('mfaQuick.unnamedSecret', '未命名秘钥'))}</strong>
                          {record.remark?.trim() ? <em>{record.remark}</em> : null}
                        </span>
                        <span className="codex-account-note-mfa-option__side">
                          {getMfaOtpToken(record.secret) || '••••••'}
                        </span>
                      </button>
                    ))}
                  </div>
                ) : null}
                {accountNoteFieldError ? (
                  <span className="codex-account-note-field-error">{accountNoteFieldError}</span>
                ) : activeAccountNoteForm.twoFactorSecret.trim() && accountNoteOtpToken ? (
                  <div className="codex-account-note-otp-preview">
                    <span>{t('accounts.accountNote.currentOtp', '当前验证码')}</span>
                    <strong>{accountNoteOtpToken}</strong>
                    <button
                      type="button"
                      className="codex-account-note-icon-btn"
                      onClick={() => void copyAccountNoteValue('otp', accountNoteOtpToken)}
                      aria-label={t('common.copy', '复制')}
                    >
                      {accountNoteCopiedKey === 'otp' ? <Check size={14} /> : <Copy size={14} />}
                    </button>
                    <em>{t('accounts.accountNote.otpRemaining', { seconds: mfaTimeRemaining, defaultValue: '{{seconds}}秒' })}</em>
                  </div>
                ) : null}
              </label>
              <label className="codex-account-note-field">
                <span>{t('accounts.accountNote.mailUrlLabel', '邮件地址')}</span>
                <div className="codex-account-note-input-row">
                  <input
                    className="codex-account-note-input"
                    type="url"
                    value={activeAccountNoteForm.mailUrl}
                    onChange={(event) => updateEditingAccountNoteForm({ mailUrl: event.target.value })}
                    placeholder={t('accounts.accountNote.mailUrlPlaceholder', '填写可打开的邮件查询网页地址')}
                    disabled={savingAccountNote}
                  />
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => void fetchAccountNoteMailPreviewForUrl(activeAccountNoteForm.mailUrl)}
                    disabled={savingAccountNote || !activeAccountNoteForm.mailUrl.trim()}
                    aria-label={t('accounts.accountNote.mailPreviewRefresh', '刷新邮件')}
                  >
                    <RefreshCw size={14} className={accountNoteMailPreviewLoading ? 'loading-spinner' : ''} />
                  </button>
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => void openUrl(activeAccountNoteForm.mailUrl.trim())}
                    disabled={savingAccountNote || !activeAccountNoteForm.mailUrl.trim()}
                    aria-label={t('accounts.accountNote.mailPreviewOpen', '浏览器查看')}
                  >
                    <ExternalLink size={14} />
                  </button>
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => void copyAccountNoteValue('mailUrl', activeAccountNoteForm.mailUrl)}
                    disabled={savingAccountNote || !activeAccountNoteForm.mailUrl.trim()}
                    aria-label={t('common.copy', '复制')}
                  >
                    {accountNoteCopiedKey === 'mailUrl' ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                </div>
                {accountNoteMailPreviewLoading ? (
                  <div className="codex-account-note-mail-preview is-loading">{t('accounts.accountNote.mailPreviewLoading', '读取邮件中...')}</div>
                ) : accountNoteMailPreviewError ? (
                  <span className="codex-account-note-field-error">{accountNoteMailPreviewError}</span>
                ) : accountNoteMailPreview ? (
                  <div className={`codex-account-note-mail-preview ${accountNoteMailPreview.status === 'changed' ? 'is-changed' : ''}`}>
                    <div className="codex-account-note-mail-preview__code">
                      <span>{t('accounts.accountNote.mailPreviewCode', '最近一条邮箱验证码')}</span>
                      <strong>{accountNoteMailPreview.code}</strong>
                      <button type="button" className="codex-account-note-icon-btn" onClick={() => void copyAccountNoteValue('mailCode', accountNoteMailPreview.code)} disabled={savingAccountNote} aria-label={t('common.copy', '复制')}>
                        {accountNoteCopiedKey === 'mailCode' ? <Check size={14} /> : <Copy size={14} />}
                      </button>
                    </div>
                    <p title={accountNoteMailPreview.snippet}>{accountNoteMailPreview.snippet}</p>
                    <em className={`codex-account-note-mail-preview__status status-${accountNoteMailPreview.status}`}>
                      {accountNoteMailPreview.status === 'changed'
                        ? t('accounts.accountNote.mailPreviewStatusChanged', { defaultValue: '新验证码 · {{time}}', time: formatAntigravityMailPreviewTime(accountNoteMailPreview.fetchedAt) })
                        : accountNoteMailPreview.status === 'unchanged'
                          ? t('accounts.accountNote.mailPreviewStatusUnchanged', { defaultValue: '未变化 · {{time}}', time: formatAntigravityMailPreviewTime(accountNoteMailPreview.fetchedAt) })
                          : t('accounts.accountNote.mailPreviewStatusInitial', { defaultValue: '获取于 {{time}}', time: formatAntigravityMailPreviewTime(accountNoteMailPreview.fetchedAt) })}
                    </em>
                    {accountNoteMailPreview.truncated ? <em>{t('accounts.accountNote.mailPreviewTruncated', '内容已截断')}</em> : null}
                  </div>
                ) : null}
              </label>
              <label className="codex-account-note-field">
                <span>{t('accounts.accountNote.phoneNumberLabel', '手机号')}</span>
                <div className="codex-account-note-input-row">
                  <input
                    className="codex-account-note-input"
                    type="tel"
                    value={activeAccountNoteForm.phoneNumber}
                    onChange={(event) => updateEditingAccountNoteForm({ phoneNumber: event.target.value })}
                    placeholder={t('accounts.accountNote.phoneNumberPlaceholder', '绑定手机号')}
                    disabled={savingAccountNote}
                  />
                  <button
                    type="button"
                    className="codex-account-note-icon-btn"
                    onClick={() => void copyAccountNoteValue('phoneNumber', activeAccountNoteForm.phoneNumber)}
                    disabled={savingAccountNote || !activeAccountNoteForm.phoneNumber.trim()}
                    aria-label={t('common.copy', '复制')}
                  >
                    {accountNoteCopiedKey === 'phoneNumber' ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                </div>
              </label>
              <label className="antigravity-account-note-field">
                <span>{t('accounts.accountNote.otherNoteLabel', '其他备注')}</span>
                <textarea
                  value={activeAccountNoteForm.note}
                  onChange={(event) => updateEditingAccountNoteForm({ note: event.target.value })}
                  placeholder={t('accounts.accountNote.placeholder', '其他交付备注、辅助邮箱或账号说明')}
                  maxLength={ANTIGRAVITY_ACCOUNT_NOTE_MAX_LENGTH}
                  rows={4}
                  disabled={savingAccountNote}
                />
                <span className="antigravity-account-note-count">
                  {activeAccountNoteForm.note.length}/{ANTIGRAVITY_ACCOUNT_NOTE_MAX_LENGTH}
                </span>
              </label>
              </>}
            </div>
            <div className="modal-footer">
              <button
                type="button"
                className="btn btn-secondary"
                onClick={closeAccountNoteModal}
                disabled={savingAccountNote}
              >
                {t('common.cancel', '取消')}
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={accountNoteReadStatus === 'failed' ? retryAccountNoteRead : () => void handleSaveAccountNote()}
                disabled={savingAccountNote || accountNoteReadStatus === 'loading'}
              >
                {savingAccountNote
                  ? t('common.saving', '保存中...')
                  : accountNoteReadStatus === 'failed' ? t('common.retry') : t('common.save', '保存')}
              </button>
            </div>
          </div>
        </div>,
        document.body
      )}

      {/* 文件损坏弹窗 */}
      {fileCorruptedError && (
        <FileCorruptedModal
          error={fileCorruptedError}
          onClose={() => setFileCorruptedError(null)}
        />
      )}
    </>
  );
}
