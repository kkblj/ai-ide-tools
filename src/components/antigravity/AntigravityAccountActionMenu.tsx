import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { TFunction } from 'i18next';
import {
  AlertTriangle,
  FileText,
  Globe,
  Info,
  MoreHorizontal,
  Tag,
  Trash2,
  Upload,
} from 'lucide-react';

interface AntigravityAccountActionMenuProps {
  t: TFunction;
  hasNote: boolean;
  hasError: boolean;
  isPendingOAuth: boolean;
  onViewDetails: () => void;
  onViewError?: () => void;
  onOpenPendingOAuth?: () => void;
  onOpenNote: () => void;
  onEditTags: () => void;
  onExport: () => void;
  onDelete: () => void;
  compact?: boolean;
}

export function AntigravityAccountActionMenu({
  t,
  hasNote,
  hasError,
  isPendingOAuth,
  onViewDetails,
  onViewError,
  onOpenPendingOAuth,
  onOpenNote,
  onEditTags,
  onExport,
  onDelete,
  compact = false,
}: AntigravityAccountActionMenuProps) {
  const [open, setOpen] = useState(false);
  const [menuPos, setMenuPos] = useState<{ top: number; left: number; openUp: boolean } | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const computePosition = () => {
    const rect = triggerRef.current?.getBoundingClientRect();
    if (!rect) return;
    const menuWidth = 176;
    const estimatedHeight = 250;
    const spaceBelow = window.innerHeight - rect.bottom;
    const openUp = spaceBelow < estimatedHeight && rect.top > estimatedHeight;
    const left = Math.max(12, Math.min(rect.right - menuWidth, window.innerWidth - menuWidth - 12));
    const top = openUp ? rect.top - 6 : rect.bottom + 6;
    setMenuPos({ top, left, openUp });
  };

  useEffect(() => {
    if (!open) return;
    computePosition();

    const handlePointerDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (
        target &&
        !triggerRef.current?.contains(target) &&
        !menuRef.current?.contains(target)
      ) {
        setOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        setOpen(false);
      }
    };
    const handleViewportChange = () => setOpen(false);

    document.addEventListener('mousedown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown, true);
    window.addEventListener('resize', handleViewportChange);
    window.addEventListener('scroll', handleViewportChange, true);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown, true);
      window.removeEventListener('resize', handleViewportChange);
      window.removeEventListener('scroll', handleViewportChange, true);
    };
  }, [open]);

  const runAndClose = (action: () => void) => {
    setOpen(false);
    action();
  };

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        className={`ag-pill-action is-more${compact ? ' is-compact' : ''}${open ? ' is-open' : ''}`}
        onClick={(event) => {
          event.stopPropagation();
          if (!open) {
            computePosition();
          }
          setOpen((prev) => !prev);
        }}
        aria-haspopup="menu"
        aria-expanded={open}
        title={t('accounts.actions.moreShort', '更多')}
      >
        <MoreHorizontal size={13} />
        <span>{t('accounts.actions.moreShort', '更多')}</span>
      </button>

      {open &&
        menuPos &&
        createPortal(
          <div
            ref={menuRef}
            className={`ag-action-popover${menuPos.openUp ? ' is-up' : ''}`}
            role="menu"
            style={{
              top: menuPos.top,
              left: menuPos.left,
            }}
            onClick={(event) => event.stopPropagation()}
          >
            {isPendingOAuth && onOpenPendingOAuth && (
              <button
                type="button"
                role="menuitem"
                className="ag-action-popover-item is-warning"
                onClick={() => runAndClose(onOpenPendingOAuth)}
              >
                <Globe size={14} />
                <span>{t('common.shared.addModal.oauth', 'OAuth 授权')}</span>
              </button>
            )}
            {hasError && onViewError && (
              <button
                type="button"
                role="menuitem"
                className="ag-action-popover-item is-danger"
                onClick={() => runAndClose(onViewError)}
              >
                <AlertTriangle size={14} />
                <span>{t('accounts.actions.viewError')}</span>
              </button>
            )}
            <button
              type="button"
              role="menuitem"
              className="ag-action-popover-item"
              onClick={() => runAndClose(onViewDetails)}
            >
              <Info size={14} />
              <span>{t('accounts.actions.viewDetails')}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={`ag-action-popover-item${hasNote ? ' is-accent' : ''}`}
              onClick={() => runAndClose(onOpenNote)}
            >
              <FileText size={14} />
              <span>
                {hasNote
                  ? t('accounts.accountNote.short', '账号备注')
                  : t('accounts.accountNote.emptyTitle', '填写账号备注')}
              </span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="ag-action-popover-item"
              onClick={() => runAndClose(onEditTags)}
            >
              <Tag size={14} />
              <span>{t('accounts.editTags', '编辑标签')}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="ag-action-popover-item"
              onClick={() => runAndClose(onExport)}
            >
              <Upload size={14} />
              <span>{t('accounts.export')}</span>
            </button>
            <div className="ag-action-popover-divider" role="separator" />
            <button
              type="button"
              role="menuitem"
              className="ag-action-popover-item is-danger"
              onClick={() => runAndClose(onDelete)}
            >
              <Trash2 size={14} />
              <span>{t('common.delete')}</span>
            </button>
          </div>,
          document.body,
        )}
    </>
  );
}
