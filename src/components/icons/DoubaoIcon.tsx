import type { CSSProperties } from 'react';

interface DoubaoIconProps {
  size?: number;
  className?: string;
  style?: CSSProperties;
}

export function DoubaoIcon({ size, className = '', style }: DoubaoIconProps) {
  const mergedStyle: CSSProperties = {
    ...(size ? { width: size, height: size } : {}),
    ...style,
  };
  return (
    <svg
      className={className}
      style={mergedStyle}
      viewBox="0 0 24 24"
      width={size ?? 18}
      height={size ?? 18}
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="doubao-bg" x1="2" y1="2" x2="22" y2="22" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#3B82F6" />
          <stop offset="55%" stopColor="#2563EB" />
          <stop offset="100%" stopColor="#06B6D4" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="20" height="20" rx="6.5" fill="url(#doubao-bg)" />
      <path
        d="M12 5.75c-3.59 0-6.5 2.6-6.5 5.8 0 1.66.78 3.16 2.04 4.22-.16.82-.58 1.65-1.18 2.28 1.24-.08 2.47-.46 3.43-1.08.7.25 1.44.38 2.21.38 3.59 0 6.5-2.6 6.5-5.8s-2.91-5.8-6.5-5.8Z"
        fill="#FFFFFF"
      />
      <circle cx="9.6" cy="11.35" r="1.25" fill="#1D4ED8" />
      <circle cx="14.4" cy="11.35" r="1.25" fill="#1D4ED8" />
      <path
        d="M10.1 13.85c.52.52 1.18.8 1.9.8s1.38-.28 1.9-.8"
        stroke="#0EA5E9"
        strokeWidth="1.35"
        strokeLinecap="round"
      />
    </svg>
  );
}
