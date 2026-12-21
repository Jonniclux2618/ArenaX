"use client";

import { useCallback, useEffect, useState } from "react";
import {
  TIMEZONE_PREFERENCE_EVENT,
  TimezonePreference,
  clearTimezonePreference,
  getBrowserTimeZone,
  readTimezonePreference,
  resolveEventTimeZone,
  writeTimezonePreference,
} from "@/lib/timezone";

export function useTimezonePreference() {
  const [preference, setPreference] = useState<TimezonePreference | null>(null);
  const [browserTimeZone, setBrowserTimeZone] = useState<string>("UTC");

  useEffect(() => {
    setPreference(readTimezonePreference());
    setBrowserTimeZone(getBrowserTimeZone("UTC"));
  }, []);

  useEffect(() => {
    const handler = (e: Event) => {
      const detail = (e as CustomEvent<TimezonePreference | null>).detail;
      setPreference(detail ?? readTimezonePreference());
    };
    window.addEventListener(TIMEZONE_PREFERENCE_EVENT, handler as EventListener);
    const onStorage = (e: StorageEvent) => {
      if (e.key === null || e.key === "arenax.timezone.preference.v1") {
        setPreference(readTimezonePreference());
      }
    };
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener(TIMEZONE_PREFERENCE_EVENT, handler as EventListener);
      window.removeEventListener("storage", onStorage);
    };
  }, []);

  const setProfileTimeZone = useCallback((timeZone: string) => {
    const next: TimezonePreference = {
      mode: "profile",
      timeZone,
      updatedAt: new Date().toISOString(),
    };
    writeTimezonePreference(next);
    setPreference(next);
  }, []);

  const useBrowserTimeZone = useCallback(() => {
    const next: TimezonePreference = {
      mode: "browser",
      updatedAt: new Date().toISOString(),
    };
    writeTimezonePreference(next);
    setPreference(next);
  }, []);

  const clearPreference = useCallback(() => {
    clearTimezonePreference();
    setPreference(null);
  }, []);

  const resolve = useCallback(
    (eventTimeZone?: string | null) =>
      resolveEventTimeZone({ preference, eventTimeZone, fallback: browserTimeZone }),
    [preference, browserTimeZone],
  );

  return {
    preference,
    browserTimeZone,
    effectiveTimeZone: resolve(null),
    setProfileTimeZone,
    useBrowserTimeZone,
    clearPreference,
    resolveEventTimeZone: resolve,
  };
}
