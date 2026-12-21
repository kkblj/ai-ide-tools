import type { TFunction } from 'i18next';
import { Clock } from 'lucide-react';
import type { AgQuotaDisplayItem } from '../presentation/platformAccountPresentation';
import { formatResetTimeDisplay, getQuotaClass } from '../utils/account';

interface Props {
  items: AgQuotaDisplayItem[];
  modelItems?: AgQuotaDisplayItem[];
  isList?: boolean;
  isNeedsReauth?: boolean;
  t: TFunction;
}

const PAID_BUCKET_WINDOWS: ReadonlyArray<{ key: string; label: string }> = [
  { key: 'gemini:5h', label: 'Gemini · 5h' },
  { key: 'claude:5h', label: 'Claude · 5h' },
  { key: 'gemini:weekly', label: 'Gemini · Weekly' },
  { key: 'claude:weekly', label: 'Claude · Weekly' },
];

const FREE_BUCKET_WINDOWS: ReadonlyArray<{ key: string; label: string }> = [
  { key: 'gemini:weekly', label: 'Gemini · Weekly' },
  { key: 'claude:weekly', label: 'Claude · Weekly' },
];

const BUCKET_KEYS = new Set(PAID_BUCKET_WINDOWS.map((window) => window.key));

function compactResetText(fullReset: string): string {
  const idx = fullReset.indexOf(' (');
  return idx > 0 ? fullReset.slice(0, idx) : fullReset;
}

function getQuotaBrandKind(key: string, label: string): 'gemini' | 'claude' | 'carbon' | 'other' {
  const lower = `${key} ${label}`.toLowerCase();
  if (lower.includes('carbon')) return 'carbon';
  if (lower.includes('claude') || lower.includes('3p')) return 'claude';
  if (lower.includes('gemini')) return 'gemini';
  return 'other';
}

function QuotaBrandIcon({ kind }: { kind: 'gemini' | 'claude' | 'carbon' | 'other' }) {
  if (kind === 'claude') {
    return (
      <svg className="ag-quota-brand-svg is-claude" viewBox="0 0 16 16" width="12" height="12" fill="none" aria-hidden="true">
        <path
          d="M8 1.5V14.5M2.37 4.75L13.63 11.25M13.63 4.75L2.37 11.25"
          stroke="currentColor"
          strokeWidth="1.75"
          strokeLinecap="round"
        />
      </svg>
    );
  }
  if (kind === 'carbon') {
    return (
      <svg className="ag-quota-brand-svg is-carbon" viewBox="0 0 16 16" width="12" height="12" fill="currentColor" aria-hidden="true">
        <path d="M8 1.5L13.5 8L8 14.5L2.5 8L8 1.5Z" />
      </svg>
    );
  }
  return (
    <svg className={`ag-quota-brand-svg is-${kind}`} viewBox="0 0 16 16" width="12" height="12" fill="currentColor" aria-hidden="true">
      <path d="M8 1C8.55 4.85 11.15 7.45 15 8C11.15 8.55 8.55 11.15 8 15C7.45 11.15 4.85 8.55 1 8C4.85 7.45 7.45 4.85 8 1Z" />
    </svg>
  );
}

export function AntigravityQuotaSection({
  items,
  modelItems = [],
  isList = false,
  isNeedsReauth = false,
  t,
}: Props) {
  if (items.length === 0 && modelItems.length === 0) {
    return (
      <div className="quota-empty" style={{ gridColumn: '1 / -1', textAlign: 'center' }}>
        {t('overview.noQuotaData')}
      </div>
    );
  }

  const renderCell = (
    key: string,
    label: string,
    item?: AgQuotaDisplayItem,
    fullWidth = false,
  ) => {
    const blockedReason = item?.blockedByWeekly ? t('common.shared.quota.weeklyLimitReached') : '';
    const percentage = item?.blockedByWeekly ? undefined : item?.percentage;
    const quotaClass = percentage == null ? 'neutral' : getQuotaClass(percentage);
    const fullReset = blockedReason || (item?.resetTime ? formatResetTimeDisplay(item.resetTime, t) : '');
    const shortReset = blockedReason || (fullReset ? compactResetText(fullReset) : '');
    const brandKind = getQuotaBrandKind(key, label);
    const isWeekly = key.includes('weekly') || label.toLowerCase().includes('weekly');

    return (
      <div
        key={key}
        className={`ag-quota-cell ${quotaClass} is-${brandKind}${isWeekly ? ' is-weekly' : ' is-short'}${fullWidth ? ' ag-quota-cell--full' : ''}`}
        title={fullReset || undefined}
      >
        <div className="ag-quota-bar-track" aria-hidden="true">
          {percentage != null && (
            <div
              className={`ag-quota-bar-fill ${quotaClass}`}
              style={{ width: `${Math.max(0, Math.min(100, percentage))}%` }}
            />
          )}
        </div>
        <div className="ag-quota-cell-content">
          <span className="ag-quota-cell-brand" aria-hidden="true">
            <QuotaBrandIcon kind={brandKind} />
          </span>
          <span className="ag-quota-cell-label" title={label}>
            {label}
          </span>
          {shortReset ? (
            <span
              className={`ag-quota-cell-reset${isWeekly ? ' is-weekly' : ' is-short'}${item?.blockedByWeekly ? ' is-blocked' : ''}`}
              title={fullReset}
            >
              <Clock size={11} className="ag-quota-reset-icon" aria-hidden="true" />
              <span>{shortReset}</span>
            </span>
          ) : null}
          <span
            className={`ag-quota-cell-pct ${quotaClass}`}
            title={blockedReason || (percentage == null ? t('overview.noQuotaData') : undefined)}
          >
            {percentage == null ? '—' : `${percentage}%`}
          </span>
        </div>
      </div>
    );
  };

  const hasBuckets = items.some((item) => BUCKET_KEYS.has(item.key));
  const hasAny5h = items.some((item) => item.key.endsWith(':5h'));
  const targetWindows = hasAny5h ? PAID_BUCKET_WINDOWS : FREE_BUCKET_WINDOWS;
  const extraItems = items.filter((item) => !BUCKET_KEYS.has(item.key));

  return (
    <>
      {items.some((item) => item.stale) && (
        <div
          className={`quota-empty ${isNeedsReauth ? 'quota-reauth-warning' : ''}`}
          style={{
            gridColumn: '1 / -1',
            ...(isNeedsReauth ? { color: 'var(--color-warning, #f59e0b)', fontWeight: 500 } : {}),
          }}
        >
          {isNeedsReauth
            ? t('common.shared.quota.cachedNeedsReauth', '⚠️ 账号需完成网页验证以继续使用（以下为上次成功数据）')
            : t('common.shared.quota.cachedRefreshFailed')}
        </div>
      )}
      {items.length > 0 && (
        <div className={`ag-quota-grid${isList ? ' ag-quota-grid--list' : ''}`}>
          {hasBuckets &&
            targetWindows.map((window) =>
              renderCell(
                window.key,
                window.label,
                items.find((item) => item.key === window.key),
              ),
            )}
          {extraItems.map((item, idx) =>
            renderCell(
              item.key,
              item.label,
              item,
              extraItems.length % 2 === 1 && idx === extraItems.length - 1,
            ),
          )}
        </div>
      )}
      {modelItems.length > 0 && (
        <details className="antigravity-model-quota-details">
          <summary>{t('modals.quota.title')}</summary>
          <div className="ag-quota-grid ag-quota-grid--list">
            {modelItems.map((item) => renderCell(item.key, item.label, item))}
          </div>
        </details>
      )}
    </>
  );
}
