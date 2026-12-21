"use client";

import { useCallback, useEffect, useState } from "react";
import {
  BANDWIDTH_PREFERENCE_EVENT,
  BANDWIDTH_PREFERENCE_KEY,
  BandwidthMode,
  BandwidthPreference,
  ResolvedBandwidthMode,
  clearBandwidthPreference,
  readBandwidthPreference,
  resolveBandwidthMode,
  writeBandwidthPreference,
} from "@/lib/bandwidth";

/**
 * Bandwidth preference with auto-mode resolution (#442).
 *
 * Mirrors `useTimezonePreference`: localStorage-backed, cross-tab sync via the
 * storage event, in-page sync via the dedicated custom event, and an effect
 * that toggles the `low-bandwidth` class on <html> so global styles and asset
 * loaders can react without prop drilling.
 */
export function useBandwidthPreference() {
  const [preference, setPreference] = useState<BandwidthPreference | null>(null);
  const [mode, setMode] = useState<ResolvedBandwidthMode>("standard");

  useEffect(() => {
    const stored = readBandwidthPreference();
    setPreference(stored);
    setMode(resolveBandwidthMode(stored));
  }, []);

  useEffect(() => {
    const handler = (e: Event) => {
      const detail = (e as CustomEvent<BandwidthPreference | null>).detail;
      const next = detail ?? readBandwidthPreference();
      setPreference(next);
      setMode(resolveBandwidthMode(next));
    };
    window.addEventListener(BANDWIDTH_PREFERENCE_EVENT, handler as EventListener);
    const onStorage = (e: StorageEvent) => {
      if (e.key === null || e.key === BANDWIDTH_PREFERENCE_KEY) {
        const next = readBandwidthPreference();
        setPreference(next);
        setMode(resolveBandwidthMode(next));
      }
    };
    window.addEventListener("storage", onStorage);
    const connection = (
      navigator as unknown as { connection?: { addEventListener?: (t: string, l: () => void) => void; removeEventListener?: (t: string, l: () => void) => void } }
    ).connection;
    const onNetworkChange = () => setMode(resolveBandwidthMode(readBandwidthPreference()));
    connection?.addEventListener?.("change", onNetworkChange);
    return () => {
      window.removeEventListener(BANDWIDTH_PREFERENCE_EVENT, handler as EventListener);
      window.removeEventListener("storage", onStorage);
      connection?.removeEventListener?.("change", onNetworkChange);
    };
  }, []);

  useEffect(() => {
    if (typeof document === "undefined") return;
    document.documentElement.classList.toggle("low-bandwidth", mode === "low");
  }, [mode]);

  const setBandwidthMode = useCallback((next: BandwidthMode) => {
    writeBandwidthPreference(next);
    setPreference(readBandwidthPreference());
  }, []);

  const clearPreference = useCallback(() => {
    clearBandwidthPreference();
    setPreference(null);
    setMode(resolveBandwidthMode(null));
  }, []);

  return {
    preference,
    mode,
    isLowBandwidth: mode === "low",
    setBandwidthMode,
    clearPreference,
  };
}
