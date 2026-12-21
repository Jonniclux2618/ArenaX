import { useEffect, useState } from "react";
import { useReducedMotion as useFramerReducedMotion } from "framer-motion";
import {
  MOTION_PREF_CHANGE_EVENT,
  readPersistedReducedMotionPref,
} from "@/lib/motion";

/**
 * Hook to detect if the user prefers reduced motion (issue #446).
 *
 * Returns true when either the OS reports `prefers-reduced-motion: reduce`
 * (framer-motion's own hook) or the user's saved accessibility preference
 * enables reduced motion. A saved "motion on" preference never overrides a
 * live system reduce setting — the two sources are OR-ed, not last-write-wins.
 *
 * Subscribes to the persisted-preference change event and cross-tab `storage`
 * events so toggling the setting elsewhere re-resolves mounted surfaces.
 */
export function useReducedMotion(): boolean {
  const systemReducedMotion = useFramerReducedMotion() ?? false;
  const [persistedReducedMotion, setPersistedReducedMotion] = useState<boolean>(
    () => readPersistedReducedMotionPref(),
  );

  useEffect(() => {
    const sync = () => setPersistedReducedMotion(readPersistedReducedMotionPref());
    window.addEventListener(MOTION_PREF_CHANGE_EVENT, sync);
    window.addEventListener("storage", sync);
    return () => {
      window.removeEventListener(MOTION_PREF_CHANGE_EVENT, sync);
      window.removeEventListener("storage", sync);
    };
  }, []);

  return systemReducedMotion || persistedReducedMotion;
}

/**
 * Helper to get animation props that respect reduced motion preferences
 * (issue #446). When reduced motion is active — from either source — or the
 * animation is disabled, animations are disabled or made instant.
 */
export function useMotionProps(isEnabled: boolean = true) {
  const prefersReducedMotion = useReducedMotion();

  if (prefersReducedMotion || !isEnabled) {
    return {
      initial: { opacity: 1 },
      animate: { opacity: 1 },
      transition: { duration: 0 },
    };
  }

  return {};
}
