/**
 * Resilient low-bandwidth mode for core competitive flows (#442).
 *
 * One preference ("standard" | "low" | "auto") drives:
 *  - bounded refresh intervals for core (match / tournament status) and
 *    nonessential (leaderboards, activity, media) data;
 *  - stale-data disclosure thresholds so users always know when a view may
 *    be out of date;
 *  - reduced nonessential image delivery (capped widths, lower quality, no
 *    remote LQIP fetch);
 *  - a request-reduction gate that NEVER applies to security-sensitive paths.
 *
 * Security boundary: authentication, wallet, dispute and score-submission
 * requests are never deferred, batched, or skipped in low-bandwidth mode.
 */

export const BANDWIDTH_PREFERENCE_KEY = "arenax.bandwidth.preference.v1";
export const BANDWIDTH_PREFERENCE_EVENT = "arenax:bandwidth-preference-changed";

export type BandwidthMode = "standard" | "low" | "auto";
export type ResolvedBandwidthMode = Exclude<BandwidthMode, "auto">;

export interface BandwidthPreference {
  mode: BandwidthMode;
  updatedAt: string;
}

/** Core competitive flows whose updates must always keep flowing. */
export type CoreFlowKind = "match_status" | "tournament_status";
/** Flows that can be slowed down further in low-bandwidth mode. */
export type NonessentialKind =
  | "leaderboards"
  | "activity_feed"
  | "spectator_feed"
  | "media";
export type RefreshKind = CoreFlowKind | NonessentialKind;

export interface NetworkHints {
  saveData?: boolean;
  effectiveType?: string;
}

export interface DataFreshness {
  isStale: boolean;
  secondsSinceUpdate: number | null;
  label: string;
}

export interface ImageDeliveryPolicy {
  maxWidth: number;
  quality: number;
  fetchLqip: boolean;
}

const BASE_INTERVALS_MS: Record<RefreshKind, number> = {
  match_status: 5_000,
  tournament_status: 10_000,
  leaderboards: 15_000,
  activity_feed: 20_000,
  spectator_feed: 8_000,
  media: 30_000,
};

/** Hard upper bounds so refresh behavior stays bounded in every mode. */
const MAX_INTERVALS_MS: Record<RefreshKind, number> = {
  match_status: 30_000,
  tournament_status: 60_000,
  leaderboards: 120_000,
  activity_feed: 180_000,
  spectator_feed: 90_000,
  media: 300_000,
};

/** Low-bandwidth multipliers: core flows degrade gently, extras degrade more. */
const LOW_MULTIPLIERS: Record<RefreshKind, number> = {
  match_status: 2,
  tournament_status: 2,
  leaderboards: 4,
  activity_feed: 4,
  spectator_feed: 4,
  media: 4,
};

const STALENESS_THRESHOLDS_MS: Record<ResolvedBandwidthMode, Record<CoreFlowKind, number>> = {
  standard: { match_status: 20_000, tournament_status: 45_000 },
  low: { match_status: 60_000, tournament_status: 120_000 },
};

const IMAGE_DELIVERY: Record<ResolvedBandwidthMode, ImageDeliveryPolicy> = {
  standard: { maxWidth: 1280, quality: 75, fetchLqip: true },
  low: { maxWidth: 640, quality: 55, fetchLqip: false },
};

/**
 * Security- and integrity-sensitive request paths. Requests to these paths
 * are never reduced, deferred, or skipped by the bandwidth layer —
 * low-bandwidth mode must not weaken any security check.
 */
const SECURITY_SENSITIVE_PATH_PATTERNS: RegExp[] = [
  /\/api\/auth\b/i,
  /\/api\/users\/me\b/i,
  /\/api\/wallet\b/i,
  /\/api\/matches\/[^/]+\/(report|dispute|evidence)\b/i,
  /\/api\/tournaments\/[^/]+\/(join|withdraw|report)\b/i,
  /\/api\/idempotency\b/i,
];

function isBrowser(): boolean {
  return typeof window !== "undefined" && typeof localStorage !== "undefined";
}

export function isBandwidthMode(value: unknown): value is BandwidthMode {
  return value === "standard" || value === "low" || value === "auto";
}

export function readBandwidthPreference(): BandwidthPreference | null {
  if (!isBrowser()) return null;
  try {
    const raw = localStorage.getItem(BANDWIDTH_PREFERENCE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<BandwidthPreference>;
    if (!isBandwidthMode(parsed.mode)) return null;
    return {
      mode: parsed.mode,
      updatedAt:
        typeof parsed.updatedAt === "string" && !Number.isNaN(Date.parse(parsed.updatedAt))
          ? parsed.updatedAt
          : new Date(0).toISOString(),
    };
  } catch {
    return null;
  }
}

export function writeBandwidthPreference(mode: BandwidthMode): BandwidthPreference {
  const next: BandwidthPreference = {
    mode,
    updatedAt: new Date().toISOString(),
  };
  if (isBrowser()) {
    try {
      localStorage.setItem(BANDWIDTH_PREFERENCE_KEY, JSON.stringify(next));
    } catch {
      // Storage unavailable — the dispatched event still updates this session.
    }
    window.dispatchEvent(new CustomEvent(BANDWIDTH_PREFERENCE_EVENT, { detail: next }));
  }
  return next;
}

export function clearBandwidthPreference(): void {
  if (!isBrowser()) return;
  localStorage.removeItem(BANDWIDTH_PREFERENCE_KEY);
  window.dispatchEvent(new CustomEvent(BANDWIDTH_PREFERENCE_EVENT, { detail: null }));
}

/**
 * Resolves the effective mode. "auto" inspects Save-Data / effective network
 * type and falls back to standard so behavior stays predictable offline.
 */
export function resolveBandwidthMode(
  preference?: BandwidthPreference | null,
  hints: NetworkHints = {},
): ResolvedBandwidthMode {
  const mode = preference?.mode ?? readBandwidthPreference()?.mode ?? "auto";
  if (mode === "low") return "low";
  if (mode === "standard") return "standard";
  const saveData = hints.saveData ?? readNavigatorSaveData();
  const effectiveType = hints.effectiveType ?? readNavigatorEffectiveType();
  if (saveData) return "low";
  if (effectiveType === "slow-2g" || effectiveType === "2g") return "low";
  return "standard";
}

function readNavigatorSaveData(): boolean {
  if (typeof navigator === "undefined") return false;
  const connection = (navigator as unknown as { connection?: { saveData?: boolean } }).connection;
  return connection?.saveData === true;
}

function readNavigatorEffectiveType(): string {
  if (typeof navigator === "undefined") return "";
  const connection = (
    navigator as unknown as { connection?: { effectiveType?: string } }
  ).connection;
  return connection?.effectiveType ?? "";
}

/**
 * Bounded refresh interval for a flow. Core flows slow down gently and never
 * exceed their hard cap; nonessential flows degrade further but still refresh.
 */
export function resolveRefreshIntervalMs(kind: RefreshKind, mode: ResolvedBandwidthMode): number {
  const base = BASE_INTERVALS_MS[kind];
  const cap = MAX_INTERVALS_MS[kind];
  if (mode === "standard") return base;
  const multiplier = LOW_MULTIPLIERS[kind];
  return Math.min(base * multiplier, cap);
}

/** Heartbeat cadence for live match sockets: kept, but slower on low mode. */
export function resolveHeartbeatIntervalMs(mode: ResolvedBandwidthMode): number {
  return mode === "low" ? 60_000 : 25_000;
}

/**
 * Whether the bandwidth layer may reduce/defer a request. Security-sensitive
 * paths always answer false, in every mode.
 */
export function shouldReduceRequest(path: string): boolean {
  return !SECURITY_SENSITIVE_PATH_PATTERNS.some((pattern) => pattern.test(path));
}

/** Asset delivery policy applied to nonessential imagery. */
export function resolveImageDeliveryPolicy(mode: ResolvedBandwidthMode): ImageDeliveryPolicy {
  return IMAGE_DELIVERY[mode];
}

/** Stale-data disclosure for a core flow. Never hides that data is outdated. */
export function describeDataFreshness(
  kind: CoreFlowKind,
  lastUpdatedAt: number | null,
  mode: ResolvedBandwidthMode,
  now: number = Date.now(),
): DataFreshness {
  if (lastUpdatedAt === null || Number.isNaN(lastUpdatedAt)) {
    return {
      isStale: false,
      secondsSinceUpdate: null,
      label: "Waiting for the first update",
    };
  }
  const ageMs = Math.max(0, now - lastUpdatedAt);
  const threshold = STALENESS_THRESHOLDS_MS[mode][kind];
  const seconds = Math.round(ageMs / 1000);
  if (ageMs > threshold) {
    return {
      isStale: true,
      secondsSinceUpdate: seconds,
      label: `Live data may be out of date — last updated ${seconds}s ago`,
    };
  }
  return {
    isStale: false,
    secondsSinceUpdate: seconds,
    label: `Updated ${seconds}s ago`,
  };
}

export const BANDWIDTH_MODE_OPTIONS: {
  value: BandwidthMode;
  label: string;
  description: string;
}[] = [
  {
    value: "auto",
    label: "Automatic",
    description: "Follow the browser's Save-Data and network-type signals.",
  },
  {
    value: "standard",
    label: "Standard",
    description: "Full refresh cadence for matches, tournaments, and extras.",
  },
  {
    value: "low",
    label: "Low bandwidth",
    description:
      "Slow nonessential polling and media; match and tournament status keep updating with bounded refresh and explicit stale notices.",
  },
];
