import { type ClassValue, clsx } from 'clsx';
import { twMerge } from 'tailwind-merge';

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function formatCurrency(amount: number, currency: string = 'USD'): string {
  return new Intl.NumberFormat('en-US', {
    style: 'currency',
    currency,
  }).format(amount);
}

export interface FormatDateOptions {
  locale?: string;
  timeZone?: string;
  includeTimeZone?: boolean;
  mode?: 'date' | 'time' | 'datetime';
}

export function formatDate(
  date: string | Date | number,
  options: FormatDateOptions | string = {},
): string {
  const d = new Date(date);
  if (Number.isNaN(d.getTime())) return 'Invalid date';

  // Backward-compat: legacy second arg was a format string in some callers; ignore it.
  const opts: FormatDateOptions = typeof options === 'string' ? {} : options;
  const locale = opts.locale || 'en-US';
  const mode = opts.mode ?? 'datetime';
  const base: Intl.DateTimeFormatOptions =
    mode === 'date'
      ? { year: 'numeric', month: 'long', day: 'numeric' }
      : mode === 'time'
        ? { hour: '2-digit', minute: '2-digit' }
        : { year: 'numeric', month: 'long', day: 'numeric', hour: '2-digit', minute: '2-digit' };
  const tzName = opts.includeTimeZone ? { timeZoneName: 'short' as const } : {};
  return new Intl.DateTimeFormat(locale, { ...base, ...tzName, ...(opts.timeZone ? { timeZone: opts.timeZone } : {}) }).format(d);
}

export function truncateText(text: string, maxLength: number): string {
  if (text.length <= maxLength) return text;
  return text.substring(0, maxLength) + '...';
}