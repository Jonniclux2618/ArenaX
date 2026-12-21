"use client";

import React, {
  createContext,
  useContext,
  useEffect,
  useState,
  useCallback,
  useRef,
  ReactNode,
} from "react";
import { a11yAnalytics, announce, A11yAnalyticsEntry, A11yEventType } from "@/lib/accessibility";
import {
  AnnouncementKind,
  AnnouncementRate,
  LIVE_ANNOUNCEMENT_EVENT,
  LIVE_ANNOUNCEMENT_KEY,
  announcementBatchWindowMs,
  normalizeAnnouncementRate,
  readAnnouncementPreference,
  shouldAnnounce,
  summarizeStatusUpdates,
  writeAnnouncementPreference,
} from "@/lib/liveAnnouncements";

// ─── Types ────────────────────────────────────────────────────────────────────

export interface AccessibilityPreferences {
  /** User has OS-level reduced-motion enabled. */
  prefersReducedMotion: boolean;
  /** User has OS-level high-contrast enabled. */
  prefersHighContrast: boolean;
  /** Whether screen-reader mode is manually enabled in settings. */
  screenReaderEnabled: boolean;
  /** Whether the keyboard is being used for navigation (shows focus rings). */
  isKeyboardUser: boolean;
}

export interface AccessibilityContextType {
  preferences: AccessibilityPreferences;
  /** Update one or more preferences (e.g. from AccessibilityOptions settings panel). */
  updatePreferences: (patch: Partial<AccessibilityPreferences>) => void;
  /**
   * Send a message to the global aria-live region (#443).
   * Urgent (assertive) messages are announced immediately at every rate;
   * polite messages are rate-gated and batched inside the rate's window.
   */
  announce: (
    message: string,
    level?: "polite" | "assertive",
    kind?: AnnouncementKind,
  ) => void;
  /** Current live-announcement verbosity chosen by the user (#443). */
  announcementRate: AnnouncementRate;
  /** Persist a new live-announcement verbosity (#443). */
  setAnnouncementRate: (rate: AnnouncementRate) => void;
  /** Track an accessibility event for analytics. */
  trackA11y: (type: A11yEventType, detail?: string) => void;
  /** All tracked events in the current session. */
  a11yEvents: A11yAnalyticsEntry[];
}

// ─── Context ──────────────────────────────────────────────────────────────────

const AccessibilityContext = createContext<AccessibilityContextType | undefined>(undefined);

// ─── Provider ─────────────────────────────────────────────────────────────────

export function AccessibilityProvider({ children }: { children: ReactNode }) {
  const [preferences, setPreferences] = useState<AccessibilityPreferences>({
    // Unified motion policy (#446): seed from the saved accessibility
    // preference OR the OS query so the class-writer below starts correct.
    prefersReducedMotion: prefersReducedMotion(),
    prefersHighContrast: false,
    screenReaderEnabled: false,
    isKeyboardUser: false,
  });

  const [a11yEvents, setA11yEvents] = useState<A11yAnalyticsEntry[]>([]);
  const keyboardRef = useRef(false);

  // ── User-controlled live-announcement rate (#443) ────────────────────────

  const [announcementRate, setAnnouncementRateState] = useState<AnnouncementRate>("standard");

  useEffect(() => {
    setAnnouncementRateState(normalizeAnnouncementRate(readAnnouncementPreference()?.rate));
  }, []);

  useEffect(() => {
    const handler = (e: Event) => {
      const detail = (e as CustomEvent<{ rate?: string } | null>).detail;
      setAnnouncementRateState(normalizeAnnouncementRate(detail?.rate));
    };
    window.addEventListener(LIVE_ANNOUNCEMENT_EVENT, handler as EventListener);
    const onStorage = (e: StorageEvent) => {
      if (e.key === null || e.key === LIVE_ANNOUNCEMENT_KEY) {
        setAnnouncementRateState(normalizeAnnouncementRate(readAnnouncementPreference()?.rate));
      }
    };
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener(LIVE_ANNOUNCEMENT_EVENT, handler as EventListener);
      window.removeEventListener("storage", onStorage);
    };
  }, []);

  const setAnnouncementRate = useCallback((rate: AnnouncementRate) => {
    writeAnnouncementPreference(rate);
    setAnnouncementRateState(rate);
  }, []);

  // ── Detect OS-level media queries ─────────────────────────────────────────

  useEffect(() => {
    if (typeof window === "undefined") return;

    const motionMq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const contrastMq = window.matchMedia("(prefers-contrast: more)");

    const handleMotion = (e: MediaQueryListEvent | MediaQueryList) => {
      // OR with the persisted preference: a live system reduce setting must
      // keep motion reduced even when the saved preference is off (#446).
      const persisted = readPersistedReducedMotionPref();
      setPreferences((prev) => ({
        ...prev,
        prefersReducedMotion: e.matches || persisted,
      }));
      if (e.matches) {
        a11yAnalytics.track("reduced_motion_detected");
        setA11yEvents(a11yAnalytics.getEvents());
      }
    };

    const handleContrast = (e: MediaQueryListEvent | MediaQueryList) => {
      setPreferences((prev) => ({ ...prev, prefersHighContrast: e.matches }));
      if (e.matches) {
        a11yAnalytics.track("high_contrast_detected");
        setA11yEvents(a11yAnalytics.getEvents());
      }
    };

    // Read initial values
    handleMotion(motionMq);
    handleContrast(contrastMq);

    motionMq.addEventListener("change", handleMotion);
    contrastMq.addEventListener("change", handleContrast);

    return () => {
      motionMq.removeEventListener("change", handleMotion);
      contrastMq.removeEventListener("change", handleContrast);
    };
  }, []);

  // ── Re-resolve reduced motion when the saved preference changes (#446) ────

  useEffect(() => {
    if (typeof window === "undefined") return;
    const handlePrefChange = () => {
      setPreferences((prev) => ({
        ...prev,
        prefersReducedMotion: prefersReducedMotion(),
      }));
    };
    window.addEventListener(MOTION_PREF_CHANGE_EVENT, handlePrefChange);
    window.addEventListener("storage", handlePrefChange);
    return () => {
      window.removeEventListener(MOTION_PREF_CHANGE_EVENT, handlePrefChange);
      window.removeEventListener("storage", handlePrefChange);
    };
  }, []);

  // ── Detect keyboard vs pointer navigation ─────────────────────────────────  // We add a `.keyboard-user` class on <body> and set `isKeyboardUser` so
  // components can conditionally render more prominent focus indicators.

  useEffect(() => {
    if (typeof window === "undefined") return;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Tab" && !keyboardRef.current) {
        keyboardRef.current = true;
        document.body.classList.add("keyboard-user");
        setPreferences((prev) => ({ ...prev, isKeyboardUser: true }));
        a11yAnalytics.track("keyboard_nav", "Tab key detected");
        setA11yEvents(a11yAnalytics.getEvents());
      }
    };

    const handlePointerDown = () => {
      if (keyboardRef.current) {
        keyboardRef.current = false;
        document.body.classList.remove("keyboard-user");
        setPreferences((prev) => ({ ...prev, isKeyboardUser: false }));
      }
    };

    window.addEventListener("keydown", handleKeyDown, { passive: true });
    window.addEventListener("pointerdown", handlePointerDown, { passive: true });

    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("pointerdown", handlePointerDown);
    };
  }, []);

  // ── Apply CSS classes to <html> for global a11y styles ────────────────────
  // Reduced motion resolves through the unified policy (#446): saved
  // accessibility preference OR the OS media query, so this writer can never
  // remove the class that the persisted-preference writer just added.

  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle(
      "reduce-motion",
      preferences.prefersReducedMotion,
    );
    root.classList.toggle("high-contrast", preferences.prefersHighContrast);
    root.classList.toggle("screen-reader", preferences.screenReaderEnabled);
  }, [preferences.prefersReducedMotion, preferences.prefersHighContrast, preferences.screenReaderEnabled]);

  // ── Axe-core in development ───────────────────────────────────────────────

  useEffect(() => {
    if (process.env.NODE_ENV !== "production") {
      Promise.all([import("@axe-core/react"), import("react-dom"), import("react")])
        .then(([axeMod, ReactDOMMod, ReactMod]) => {
          const ReactDOM = ReactDOMMod.default;
          const ReactLib = ReactMod.default;
          axeMod.default(ReactLib, ReactDOM, 1_000, undefined, undefined, (results) => {
            const violations = results?.violations ?? [];
            if (violations.length > 0) {
              violations.forEach((v) => {
                a11yAnalytics.track("violation_detected", `${v.id}: ${v.description}`);
              });
              setA11yEvents(a11yAnalytics.getEvents());
            }
          });
        })
        .catch(() => {/* axe-core is optional */});
    }
  }, []);

  // ── Public API ────────────────────────────────────────────────────────────

  const updatePreferences = useCallback((patch: Partial<AccessibilityPreferences>) => {
    setPreferences((prev) => ({ ...prev, ...patch }));
  }, []);

  const trackA11y = useCallback((type: A11yEventType, detail?: string) => {
    a11yAnalytics.track(type, detail);
    setA11yEvents(a11yAnalytics.getEvents());
  }, []);

  // #443: polite announcements queue inside the rate's batching window so
  // noisy live updates collapse into one screen-reader utterance. Urgent
  // messages bypass the queue and are announced immediately.
  const politeQueueRef = useRef<string[]>([]);
  const rateRef = useRef<AnnouncementRate>(announcementRate);
  rateRef.current = announcementRate;

  useEffect(() => {
    const flush = () => {
      const batch = politeQueueRef.current;
      politeQueueRef.current = [];
      const summary = summarizeStatusUpdates(batch);
      if (summary) {
        announce(summary, "polite");
        trackA11y("screen_reader_announced", summary.slice(0, 80));
      }
    };
    const timer = setInterval(flush, announcementBatchWindowMs(announcementRate));
    return () => {
      clearInterval(timer);
    };
  }, [announcementRate, trackA11y]);

  const announceMessage = useCallback(
    (message: string, level: "polite" | "assertive" = "polite", kind: AnnouncementKind = "status") => {
      if (level === "assertive" || kind === "urgent") {
        announce(message, "assertive");
        trackA11y("screen_reader_announced", message.slice(0, 80));
        return;
      }
      if (!shouldAnnounce(kind, rateRef.current)) return;
      politeQueueRef.current = [...politeQueueRef.current, message];
    },
    [trackA11y],
  );

  return (
    <AccessibilityContext.Provider
      value={{
        preferences,
        updatePreferences,
        announce: announceMessage,
        announcementRate,
        setAnnouncementRate,
        trackA11y,
        a11yEvents,
      }}
    >
      {children}
    </AccessibilityContext.Provider>
  );
}

// ─── Hook ─────────────────────────────────────────────────────────────────────

export function useAccessibility(): AccessibilityContextType {
  const ctx = useContext(AccessibilityContext);
  if (!ctx) {
    throw new Error("useAccessibility must be used within an AccessibilityProvider");
  }
  return ctx;
}
