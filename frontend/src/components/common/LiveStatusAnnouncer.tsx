"use client";

import React, { useEffect, useMemo, useRef, useState } from "react";
import type { AnnouncementDomain, AnnouncementKind } from "@/lib/liveAnnouncements";
import type { DataFreshness } from "@/lib/bandwidth";
import {
  announcementBatchWindowMs,
  coalesceAnnouncements,
  normalizeAnnouncementRate,
  readAnnouncementPreference,
  shouldAnnounce,
  staleDataMessage,
  summarizeStatusUpdates,
} from "@/lib/liveAnnouncements";

export interface LiveStatusAnnouncerProps {
  /** Which core competitive flow the announcements describe. */
  domain: AnnouncementDomain;
  /** Latest polite status message; repeated values re-announce once batched. */
  politeMessage?: string;
  /** Urgent message; bypasses batching and rate gating entirely. */
  assertiveMessage?: string;
  /** Routine detail messages collapsed into one announcement per window. */
  detailMessages?: string[];
  /** Stale-data disclosure (#442) announced once when data becomes stale. */
  stale?: DataFreshness | null;
  /** Optional announcement rate override (tests / embedders). */
  rateOverride?: string;
}

/**
 * Rate-aware live-region announcer for match and tournament events (#443).
 *
 * - Renders one `role="status"` polite region and one `role="alert"`
 *   assertive region, both visually hidden.
 * - Polite/detail messages are queued and flushed once per batching window,
 *   collapsing noisy update bursts into a single announcement.
 * - Urgent messages are written to the assertive region immediately, at every
 *   announcement rate, so tuning verbosity never hides urgent state changes.
 * - Stale-data disclosure (#442) is announced politely exactly once per stale
 *   transition so users always know when a view may be out of date.
 */
export function LiveStatusAnnouncer({
  domain,
  politeMessage,
  assertiveMessage,
  detailMessages,
  stale,
  rateOverride,
}: LiveStatusAnnouncerProps) {
  const rate = useMemo(
    () => normalizeAnnouncementRate(rateOverride ?? readAnnouncementPreference()?.rate ?? "standard"),
    [rateOverride],
  );
  const batchWindowMs = announcementBatchWindowMs(rate);

  const [politeText, setPoliteText] = useState("");
  const [assertiveText, setAssertiveText] = useState("");

  const queueRef = useRef<string[]>([]);
  const flushTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const lastAssertiveRef = useRef<string>("");
  const lastPoliteRef = useRef<string>("");
  const staleAnnouncedRef = useRef(false);

  const flushQueue = () => {
    const batch = queueRef.current;
    queueRef.current = [];
    const summary = summarizeStatusUpdates(batch);
    if (summary) {
      setPoliteText(summary);
    }
  };

  // Urgent path: immediate, unbatched, announced at every rate.
  useEffect(() => {
    if (!assertiveMessage) return;
    if (assertiveMessage === lastAssertiveRef.current) return;
    lastAssertiveRef.current = assertiveMessage;
    setAssertiveText(assertiveMessage);
  }, [assertiveMessage]);

  // Batched path: queue polite and rate-eligible detail messages, flush on
  // the batching window so bursts collapse into one announcement.
  useEffect(() => {
    const queued: string[] = [];
    if (
      politeMessage &&
      politeMessage !== lastPoliteRef.current &&
      shouldAnnounce("status" satisfies AnnouncementKind, rate)
    ) {
      lastPoliteRef.current = politeMessage;
      queued.push(politeMessage);
    }
    if (shouldAnnounce("detail" satisfies AnnouncementKind, rate)) {
      queued.push(...(detailMessages ?? []));
    }
    if (queued.length > 0) {
      queueRef.current = coalesceAnnouncements([...queueRef.current, ...queued]);
    }
  }, [politeMessage, detailMessages, rate]);

  useEffect(() => {
    flushTimerRef.current = setInterval(flushQueue, batchWindowMs);
    return () => {
      if (flushTimerRef.current !== null) {
        clearInterval(flushTimerRef.current);
        flushTimerRef.current = null;
      }
    };
  }, [batchWindowMs]);

  // Stale disclosure: announced once per stale transition, never urgent.
  useEffect(() => {
    if (!stale?.isStale) {
      staleAnnouncedRef.current = false;
      return;
    }
    if (!staleAnnouncedRef.current && stale.secondsSinceUpdate !== null) {
      staleAnnouncedRef.current = true;
      queueRef.current = coalesceAnnouncements([
        ...queueRef.current,
        staleDataMessage(domain, stale.secondsSinceUpdate),
      ]);
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stale?.isStale, stale?.secondsSinceUpdate, domain]);

  return (
    <>
      <div
        role="status"
        aria-live="polite"
        aria-atomic="true"
        className="sr-only"
        data-testid="live-status-polite"
      >
        {politeText}
      </div>
      <div
        role="alert"
        aria-live="assertive"
        aria-atomic="true"
        className="sr-only"
        data-testid="live-status-assertive"
      >
        {assertiveText}
      </div>
    </>
  );
}

export default LiveStatusAnnouncer;
