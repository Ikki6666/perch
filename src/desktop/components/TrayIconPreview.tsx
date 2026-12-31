import * as React from 'react';
import type { TrayIconId } from '../../types/settings.js';

export function TrayIconPreview({ icon }: { icon: TrayIconId }) {
  if (icon === 'bird') return <svg viewBox="0 0 22 18" aria-hidden="true">
    <defs>
      <mask id="perch-eye-cutout">
        <rect width="22" height="18" fill="white" />
        <circle cx="14.4" cy="6.7" r=".85" fill="black" />
      </mask>
    </defs>
    <path d="M9.1 10.2 3.2 5.7M9.2 10.1 2.3 9.1M9.4 10.5 4.1 13.7M9.6 10.8 6.5 15.1" fill="none" stroke="currentColor" strokeWidth="2.25" strokeLinecap="round" />
    <path d="M12.4 2.3c2.6 0 4.4 2.1 4.4 4.9 0 3.2-1.7 5.8-4.7 5.8s-4.5-2.3-4.5-5.5c0-2.9 2-5.2 4.8-5.2Z" mask="url(#perch-eye-cutout)" />
    <path d="M10.7 3.5 10 1.4M12.8 3.1l.5-2" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    <path d="m16.6 6.5 4.1 1.5-4.2 1.5Z" />
    <path d="M3.5 16h15" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" />
  </svg>;
  if (icon === 'cat') return <svg viewBox="0 0 18 18" aria-hidden="true">
    <path d="M4.1 8.3 4.3 3l4.1 3 3.3-3 .3 5.3c1 1.1 1.5 2.4 1.5 3.7 0 3.2-2 5-4.5 5s-4.5-1.8-4.5-5c0-1.3.5-2.6 1.6-3.7Z" />
  </svg>;
  if (icon === 'spark') return <svg viewBox="0 0 18 18" aria-hidden="true">
    <path d="m9 1.7 1.8 5.5L16.3 9l-5.5 1.8L9 16.3l-1.8-5.5L1.7 9l5.5-1.8Z" />
  </svg>;
  if (icon === 'paw') return <svg viewBox="0 0 18 18" aria-hidden="true">
    <ellipse cx="9" cy="11.8" rx="4.6" ry="3.7" />
    <ellipse cx="4.2" cy="8.5" rx="1.6" ry="1.9" />
    <ellipse cx="7.1" cy="5.6" rx="1.65" ry="2" />
    <ellipse cx="10.9" cy="5.6" rx="1.65" ry="2" />
    <ellipse cx="13.8" cy="8.5" rx="1.6" ry="1.9" />
  </svg>;
  return <svg viewBox="0 0 18 18" aria-hidden="true">
    <rect x="4" y="3" width="4" height="4" rx="1.2" />
    <rect x="10" y="3" width="4" height="4" rx="1.2" />
    <rect x="4" y="9" width="4" height="4" rx="1.2" />
    <circle cx="12" cy="11" r="2" />
    <path d="M4 16h10" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
  </svg>;
}
