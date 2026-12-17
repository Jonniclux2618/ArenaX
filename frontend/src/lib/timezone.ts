export const TIMEZONE_PREFERENCE_KEY = "arenax.timezone.preference.v1";
export const TIMEZONE_PREFERENCE_EVENT = "arenax:timezone-preference-changed";

export type TimezoneMode = "browser" | "profile" | "event";

export interface TimezonePreference {
  mode: Exclude<TimezoneMode, "event">;
  /** IANA timezone name, e.g. "America/New_York". Required when mode is "profile". */
  timeZone?: string;
  /** ISO timestamp when the preference was last updated. */
  updatedAt: string;
}

export interface ResolveTimezoneOptions {
  preference?: TimezonePreference | null;
  eventTimeZone?: string | null;
  fallback?: string;
}

const IANA_TZ_RE = /^[A-Za-z_]+(?:\/[A-Za-z0-9_\-+]+)+$/;

export function isValidIanaTimeZone(value: unknown): value is string {
  if (typeof value !== "string" || !value.trim()) return false;
  const tz = value.trim();
  if (!IANA_TZ_RE.test(tz) && tz !== "UTC") return false;
  try {
    new Intl.DateTimeFormat("en-US", { timeZone: tz }).format(new Date());
    return true;
  } catch {
    return false;
  }
}

export function getBrowserTimeZone(fallback = "UTC"): string {
  try {
    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return isValidIanaTimeZone(tz) ? tz : fallback;
  } catch {
    return fallback;
  }
}

export function readTimezonePreference(): TimezonePreference | null {
  if (typeof window === "undefined") return null;
  try {
    const raw = window.localStorage.getItem(TIMEZONE_PREFERENCE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<TimezonePreference>;
    if (parsed.mode !== "browser" && parsed.mode !== "profile") return null;
    if (parsed.mode === "profile" && !isValidIanaTimeZone(parsed.timeZone)) {
      return null;
    }
    return {
      mode: parsed.mode,
      timeZone: parsed.mode === "profile" ? String(parsed.timeZone) : undefined,
      updatedAt:
        typeof parsed.updatedAt === "string" && !Number.isNaN(Date.parse(parsed.updatedAt))
          ? parsed.updatedAt
          : new Date(0).toISOString(),
    };
  } catch {
    return null;
  }
}

export function writeTimezonePreference(pref: TimezonePreference): void {
  if (typeof window === "undefined") return;
  const normalized: TimezonePreference = {
    mode: pref.mode,
    timeZone: pref.mode === "profile" && isValidIanaTimeZone(pref.timeZone) ? pref.timeZone : undefined,
    updatedAt: pref.updatedAt || new Date().toISOString(),
  };
  window.localStorage.setItem(TIMEZONE_PREFERENCE_KEY, JSON.stringify(normalized));
  window.dispatchEvent(new CustomEvent(TIMEZONE_PREFERENCE_EVENT, { detail: normalized }));
}

export function clearTimezonePreference(): void {
  if (typeof window === "undefined") return;
  window.localStorage.removeItem(TIMEZONE_PREFERENCE_KEY);
  window.dispatchEvent(new CustomEvent(TIMEZONE_PREFERENCE_EVENT, { detail: null }));
}

/**
 * Resolve the timezone to use for rendering an event instant.
 * Precedence: explicit event timezone (when requested by caller) > profile/browser preference > browser > fallback.
 */
export function resolveEventTimeZone(opts: ResolveTimezoneOptions = {}): string {
  const fallback = isValidIanaTimeZone(opts.fallback) ? opts.fallback! : "UTC";
  if (isValidIanaTimeZone(opts.eventTimeZone)) return opts.eventTimeZone!.trim();
  const pref = opts.preference ?? readTimezonePreference();
  if (pref?.mode === "profile" && isValidIanaTimeZone(pref.timeZone)) {
    return pref.timeZone!.trim();
  }
  return getBrowserTimeZone(fallback);
}

export interface FormatEventInstantOptions {
  date: string | Date | number;
  locale?: string;
  timeZone?: string | null;
  eventTimeZone?: string | null;
  preference?: TimezonePreference | null;
  includeTimeZoneName?: boolean;
  /** 'date' | 'time' | 'datetime' */
  mode?: "date" | "time" | "datetime";
  formatOptions?: Intl.DateTimeFormatOptions;
}

export interface FormattedEventInstant {
  text: string;
  iso: string;
  timeZone: string;
  source: "event" | "profile" | "browser" | "fallback";
  label: string;
}

function sourceFor(opts: ResolveTimezoneOptions, resolved: string): FormattedEventInstant["source"] {
  if (isValidIanaTimeZone(opts.eventTimeZone) && opts.eventTimeZone!.trim() === resolved) return "event";
  const pref = opts.preference ?? null;
  if (pref?.mode === "profile" && pref.timeZone === resolved) return "profile";
  const browser = getBrowserTimeZone("UTC");
  if (resolved === browser) return "browser";
  return "fallback";
}

export function formatEventInstant(opts: FormatEventInstantOptions): FormattedEventInstant {
  const d = new Date(opts.date);
  if (Number.isNaN(d.getTime())) {
    return {
      text: "Invalid date",
      iso: "",
      timeZone: "UTC",
      source: "fallback",
      label: "UTC",
    };
  }
  const timeZone = resolveEventTimeZone({
    preference: opts.preference,
    eventTimeZone: opts.eventTimeZone,
    fallback: "UTC",
  });
  const mode = opts.mode ?? "datetime";
  const base: Intl.DateTimeFormatOptions =
    mode === "date"
      ? { year: "numeric", month: "short", day: "numeric" }
      : mode === "time"
        ? { hour: "2-digit", minute: "2-digit" }
        : { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" };
  const includeTz = opts.includeTimeZoneName ?? true;
  const formatOptions: Intl.DateTimeFormatOptions = {
    ...base,
    ...(includeTz ? { timeZoneName: "short" } : {}),
    ...opts.formatOptions,
    timeZone,
  };
  const locale = opts.locale || "en-US";
  const text = new Intl.DateTimeFormat(locale, formatOptions).format(d);
  const source = sourceFor({ preference: opts.preference, eventTimeZone: opts.eventTimeZone }, timeZone);
  const label = timeZoneLabel(timeZone, d, locale);
  return { text, iso: d.toISOString(), timeZone, source, label };
}

export function timeZoneLabel(timeZone: string, at: Date = new Date(), locale = "en-US"): string {
  try {
    const parts = new Intl.DateTimeFormat(locale, {
      timeZone,
      timeZoneName: "short",
      hour: "2-digit",
    }).formatToParts(at);
    const tzPart = parts.find((p) => p.type === "timeZoneName")?.value;
    return tzPart ? `${timeZone} (${tzPart})` : timeZone;
  } catch {
    return timeZone;
  }
}

export function getTimeZoneOffsetMinutes(timeZone: string, at: Date): number {
  // Compute offset by formatting the same instant in UTC and target tz.
  const dtf = new Intl.DateTimeFormat("en-US", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  });
  const parts = dtf.formatToParts(at);
  const get = (type: string) => Number(parts.find((p) => p.type === type)?.value ?? "0");
  const asUTC = Date.UTC(get("year"), get("month") - 1, get("day"), get("hour"), get("minute"), get("second"));
  return Math.round((asUTC - at.getTime()) / 60000);
}

/**
 * Returns a DST boundary diagnostic for a timezone around a given instant.
 * Useful for tests and operator diagnostics.
 */
export function getDstTransitionInfo(timeZone: string, around: Date): {
  timeZone: string;
  offsetMinutesBefore: number;
  offsetMinutesAfter: number;
  crossesDstBoundary: boolean;
} {
  const before = new Date(around.getTime() - 2 * 60 * 60 * 1000);
  const after = new Date(around.getTime() + 2 * 60 * 60 * 1000);
  const offsetMinutesBefore = getTimeZoneOffsetMinutes(timeZone, before);
  const offsetMinutesAfter = getTimeZoneOffsetMinutes(timeZone, after);
  return {
    timeZone,
    offsetMinutesBefore,
    offsetMinutesAfter,
    crossesDstBoundary: offsetMinutesBefore !== offsetMinutesAfter,
  };
}

export function listSupportedTimeZones(): string[] {
  // Intl.supportedValuesOf is available in modern runtimes; fall back to a safe list.
  const intlAny = Intl as unknown as { supportedValuesOf?: (key: string) => string[] };
  if (typeof intlAny.supportedValuesOf === "function") {
    try {
      const vals = intlAny.supportedValuesOf("timeZone");
      if (Array.isArray(vals) && vals.length) return vals;
    } catch {
      // fall through
    }
  }
  return [
    "UTC",
    "America/New_York",
    "America/Chicago",
    "America/Denver",
    "America/Los_Angeles",
    "Europe/London",
    "Europe/Paris",
    "Europe/Berlin",
    "Africa/Lagos",
    "Asia/Dubai",
    "Asia/Singapore",
    "Asia/Tokyo",
    "Australia/Sydney",
  ];
}
