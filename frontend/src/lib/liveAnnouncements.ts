/**
 * Accessible live updates with user-controlled announcement rate (#443).
 *
 * Match and tournament events are announced through proper live-region
 * semantics. Noisy updates are batched inside a rate-dependent window, and
 * urgent state changes are always announced — users can tune verbosity
 * without ever hiding urgent transitions.
 */

export const LIVE_ANNOUNCEMENT_KEY = "arenax.live.announcements.v1";
export const LIVE_ANNOUNCEMENT_EVENT = "arenax:live-announcements-changed";

export type AnnouncementRate = "essential" | "standard" | "detailed";
export type AnnouncementKind = "urgent" | "status" | "detail";
export type AnnouncementDomain = "match" | "tournament";

export interface LiveAnnouncementPreference {
  rate: AnnouncementRate;
  updatedAt: string;
}

/** Status values that must always interrupt (assertive) when reached. */
export const URGENT_STATUSES: string[] = [
  "disputed",
  "cancelled",
  "failed",
  "suspended",
];

/**
 * Batching windows: noisy updates inside a window collapse into one
 * announcement. Urgent messages bypass batching entirely.
 */
const BATCH_WINDOW_MS: Record<AnnouncementRate, number> = {
  essential: 1_500,
  standard: 750,
  detailed: 250,
};

/** Rates at which each announcement kind is voiced. */
const ANNOUNCED_KINDS: Record<AnnouncementRate, AnnouncementKind[]> = {
  essential: ["urgent"],
  standard: ["urgent", "status"],
  detailed: ["urgent", "status", "detail"],
};

function isBrowser(): boolean {
  return typeof window !== "undefined" && typeof localStorage !== "undefined";
}

export function isAnnouncementRate(value: unknown): value is AnnouncementRate {
  return value === "essential" || value === "standard" || value === "detailed";
}

export function readAnnouncementPreference(): LiveAnnouncementPreference | null {
  if (!isBrowser()) return null;
  try {
    const raw = localStorage.getItem(LIVE_ANNOUNCEMENT_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<LiveAnnouncementPreference>;
    if (!isAnnouncementRate(parsed.rate)) return null;
    return {
      rate: parsed.rate,
      updatedAt:
        typeof parsed.updatedAt === "string" && !Number.isNaN(Date.parse(parsed.updatedAt))
          ? parsed.updatedAt
          : new Date(0).toISOString(),
    };
  } catch {
    return null;
  }
}

export function writeAnnouncementPreference(rate: AnnouncementRate): LiveAnnouncementPreference {
  const next: LiveAnnouncementPreference = { rate, updatedAt: new Date().toISOString() };
  if (isBrowser()) {
    try {
      localStorage.setItem(LIVE_ANNOUNCEMENT_KEY, JSON.stringify(next));
    } catch {
      // Storage unavailable — the dispatched event still updates this session.
    }
    window.dispatchEvent(new CustomEvent(LIVE_ANNOUNCEMENT_EVENT, { detail: next }));
  }
  return next;
}

export function clearAnnouncementPreference(): void {
  if (!isBrowser()) return;
  localStorage.removeItem(LIVE_ANNOUNCEMENT_KEY);
  window.dispatchEvent(new CustomEvent(LIVE_ANNOUNCEMENT_EVENT, { detail: null }));
}

export function normalizeAnnouncementRate(value: unknown): AnnouncementRate {
  return isAnnouncementRate(value) ? value : "standard";
}

/** Rate gating. Urgent changes are announced at every rate. */
export function shouldAnnounce(kind: AnnouncementKind, rate: AnnouncementRate): boolean {
  return ANNOUNCED_KINDS[rate].includes(kind);
}

/** Batching window for the given rate. */
export function announcementBatchWindowMs(rate: AnnouncementRate): number {
  return BATCH_WINDOW_MS[rate];
}

/** Removes empty and duplicate messages while preserving order. */
export function coalesceAnnouncements(messages: string[]): string[] {
  const seen = new Set<string>();
  const kept: string[] = [];
  for (const message of messages) {
    const trimmed = message.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    kept.push(trimmed);
  }
  return kept;
}

/**
 * Builds the single announcement text for a batch of status updates.
 * Noisy streams collapse to at most three distinct updates.
 */
export function summarizeStatusUpdates(updates: string[]): string {
  const unique = coalesceAnnouncements(updates);
  if (unique.length === 0) return "";
  const capped = unique.slice(0, 3);
  const suffix = unique.length > capped.length ? `, and ${unique.length - capped.length} more` : "";
  return `Updates: ${capped.join("; ")}${suffix}.`;
}

/** Urgent status transitions are never rate-limited. */
export function isUrgentStatus(status: string | null | undefined): boolean {
  if (!status) return false;
  return URGENT_STATUSES.includes(status.toLowerCase());
}

/** Polite status message for a core-flow transition. */
export function statusTransitionMessage(
  domain: AnnouncementDomain,
  status: string,
): string {
  const readable = (status || "unknown").replace(/_/g, " ");
  const noun = domain === "match" ? "Match" : "Tournament";
  return `${noun} status changed to ${readable}.`;
}

/** Assertive message for urgent transitions; used with role="alert". */
export function urgentStatusMessage(
  domain: AnnouncementDomain,
  status: string,
): string {
  const readable = (status || "unknown").replace(/_/g, " ");
  const noun = domain === "match" ? "Match" : "Tournament";
  return `${noun} needs attention: status is ${readable}.`;
}

/** Stale-data disclosure announcement (always polite, never urgent). */
export function staleDataMessage(domain: AnnouncementDomain, seconds: number): string {
  const noun = domain === "match" ? "match" : "tournament";
  return `Live ${noun} data may be out of date; last updated ${seconds}s ago.`;
}

export const ANNOUNCEMENT_RATE_OPTIONS: {
  value: AnnouncementRate;
  label: string;
  description: string;
}[] = [
  {
    value: "essential",
    label: "Essential only",
    description: "Announce only urgent match and tournament changes.",
  },
  {
    value: "standard",
    label: "Standard",
    description: "Announce status changes and urgent updates, batched.",
  },
  {
    value: "detailed",
    label: "Detailed",
    description: "Also announce routine live-feed details, batched.",
  },
];
