"use client";

import { useCallback, useEffect, useRef, useState } from "react";

/**
 * useCursorHistory — resumable large-history paging (issue #447).
 *
 * Accumulates opaque-cursor pages into one list while:
 * - de-duplicating rows by id, so a provider that re-delivers a boundary row
 *   can never render it twice;
 * - keeping `hasMore` strictly from the server's `nextCursor` (its absence is
 *   the end-of-list contract — clients never synthesize a cursor);
 * - exposing an explicit retry that re-issues the *failed* page with the same
 *   cursor, so retries cannot skip rows;
 * - resetting everything when `resetKey` changes (filter/navigation changes),
 *   preserving the caller's filter state across reloads.
 */

export interface CursorPage<T> {
  items: T[];
  nextCursor?: string | null;
}

export interface UseCursorHistoryOptions<T> {
  fetchPage: (cursor: string | undefined) => Promise<CursorPage<T>>;
  /** Stable identity of a row; defaults to `item.id`. */
  idOf?: (item: T) => string;
  /** Changing this key clears the list and restarts from the first page. */
  resetKey?: string;
}

export interface UseCursorHistoryResult<T> {
  items: T[];
  loading: boolean;
  error: Error | null;
  hasMore: boolean;
  loadMore: () => Promise<void>;
  retry: () => Promise<void>;
  reset: () => void;
}

export function useCursorHistory<T>({
  fetchPage,
  idOf,
  resetKey,
}: UseCursorHistoryOptions<T>): UseCursorHistoryResult<T> {
  const [items, setItems] = useState<T[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<Error | null>(null);
  const [hasMore, setHasMore] = useState(true);

  const cursorRef = useRef<string | undefined>(undefined);
  const loadingRef = useRef(false);
  const fetchRef = useRef(fetchPage);
  fetchRef.current = fetchPage;
  const idOfRef = useRef(idOf);
  idOfRef.current = idOf;

  const load = useCallback(async (cursor: string | undefined) => {
    if (loadingRef.current) return;
    loadingRef.current = true;
    setLoading(true);
    setError(null);
    try {
      const page = await fetchRef.current(cursor);
      cursorRef.current = page.nextCursor ?? undefined;
      setHasMore(page.nextCursor != null);
      setItems((prev) => {
        const seen = new Set<string>();
        for (const existing of prev) {
          seen.add((idOfRef.current ?? defaultIdOf)(existing));
        }
        const merged = [...prev];
        for (const candidate of page.items) {
          const key = (idOfRef.current ?? defaultIdOf)(candidate);
          if (seen.has(key)) continue;
          seen.add(key);
          merged.push(candidate);
        }
        return merged;
      });
    } catch (err) {
      setError(err instanceof Error ? err : new Error(String(err)));
    } finally {
      loadingRef.current = false;
      setLoading(false);
    }
  }, []);

  const loadMore = useCallback(() => load(cursorRef.current), [load]);

  /** Re-issues the failed page with the cursor that failed — never advances. */
  const retry = useCallback(() => load(cursorRef.current), [load]);

  const reset = useCallback(() => {
    cursorRef.current = undefined;
    setItems([]);
    setError(null);
    setHasMore(true);
    setLoading(false);
    loadingRef.current = false;
  }, []);

  // Initial page (and restart when the filter/navigation key changes).
  useEffect(() => {
    cursorRef.current = undefined;
    setItems([]);
    setError(null);
    setHasMore(true);
    loadingRef.current = false;
    setLoading(false);
    void load(undefined);
  }, [load, resetKey]);

  return { items, loading, error, hasMore, loadMore, retry, reset };
}

function defaultIdOf(item: unknown): string {
  if (item && typeof item === "object" && "id" in item) {
    const value = (item as { id?: unknown }).id;
    if (typeof value === "string" || typeof value === "number") {
      return String(value);
    }
  }
  return JSON.stringify(item);
}
