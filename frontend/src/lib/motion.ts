/**
 * Unified motion policy (issue #446).
 *
 * Reduced motion resolves from two sources — the OS `prefers-reduced-motion`
 * media query and the user's saved accessibility preference — and every
 * consumer (the CSS kill-switch writers and the framer-motion hook in
 * `hooks/useReducedMotion.ts`) reads those sources through this module so the
 * three can never disagree about what "reduce motion" means.
 */

export const MOTION_PREF_STORAGE_KEY = "arenax_user_preferences";

/** Custom event fired whenever the persisted motion preference changes. */
export const MOTION_PREF_CHANGE_EVENT = "arenax:motion-pref-change";

/** Motion duration tokens — components must use these, never hard-code durations. */
export const MOTION_TOKENS = {
  fast: "var(--duration-fast)",
  normal: "var(--duration-normal)",
  slow: "var(--duration-slow)",
} as const;

interface PersistedAccessibilityPrefs {
  accessibility?: { reducedMotion?: unknown };
}

/** The versioned wrapper shape that `UserPreferencesContext` stores. */
interface VersionedPrefs {
  version?: number;
  data?: PersistedAccessibilityPrefs;
}

function readPersistedPrefs(): PersistedAccessibilityPrefs | null {
  if (typeof window === "undefined") return null;
  try {
    const raw = window.localStorage.getItem(MOTION_PREF_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as VersionedPrefs | PersistedAccessibilityPrefs;
    if (!parsed || typeof parsed !== "object") return null;
    // Handle the versioned wrapper `{ version, data: { accessibility } }`
    if ("data" in parsed && parsed.data && typeof parsed.data === "object") {
      return parsed.data as PersistedAccessibilityPrefs;
    }
    // Fall through for any legacy/bare shape
    return parsed as PersistedAccessibilityPrefs;
  } catch {
    return null;
  }
}

/** True only when the saved accessibility preference explicitly enables reduced motion. */
export function readPersistedReducedMotionPref(): boolean {
  const prefs = readPersistedPrefs();
  return prefs?.accessibility?.reducedMotion === true;
}

/** True when the OS reports `prefers-reduced-motion: reduce`. */
export function systemPrefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  try {
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  } catch {
    return false;
  }
}

/** Canonical resolution rule: saved preference OR system setting. */
export function prefersReducedMotion(): boolean {
  return readPersistedReducedMotionPref() || systemPrefersReducedMotion();
}

/** Notifies hook subscribers that the persisted preference changed. */
export function broadcastMotionPrefChange(): void {
  if (typeof window === "undefined") return;
  try {
    window.dispatchEvent(new Event(MOTION_PREF_CHANGE_EVENT));
  } catch {
    /* dispatch is best-effort */
  }
}
