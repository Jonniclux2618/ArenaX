/**
 * Cursor history hook (#447).
 *
 * Pins the resumable-pagination contract at the UI state layer:
 *  - pages accumulate while boundary duplicates are de-duplicated by id;
 *  - `hasMore` follows the server's `nextCursor` and its absence ends the
 *    listing — the hook never synthesizes a cursor;
 *  - a failed page exposes an explicit retry that re-issues the same cursor,
 *    so retries cannot skip rows;
 *  - changing the reset key (filters/navigation) restarts from the first page
 *    with an undefined cursor.
 */

import { renderHook, act, waitFor } from "@testing-library/react";
import { useCursorHistory } from "@/hooks/useCursorHistory";

interface Row {
  id: string;
}

function page(items: Row[], nextCursor?: string) {
  return { items, nextCursor };
}

describe("useCursorHistory (#447)", () => {
  it("accumulates pages, de-duplicates boundary rows, and ends with nextCursor", async () => {
    const fetchPage = jest
      .fn()
      .mockResolvedValueOnce(page([{ id: "a" }, { id: "b" }], "c1"))
      .mockResolvedValueOnce(page([{ id: "b" }, { id: "d" }], undefined));

    const { result } = renderHook(() => useCursorHistory<Row>({ fetchPage }));

    await waitFor(() => expect(result.current.items).toHaveLength(2));
    expect(fetchPage).toHaveBeenCalledWith(undefined);

    await act(async () => {
      await result.current.loadMore();
    });

    expect(fetchPage).toHaveBeenCalledWith("c1");
    // The re-delivered boundary row "b" must not render twice.
    expect(result.current.items.map((row) => row.id)).toEqual(["a", "b", "d"]);
    expect(result.current.hasMore).toBe(false);
    expect(result.current.error).toBeNull();
  });

  it("exposes a failed page and retries it with the same cursor", async () => {
    const fetchPage = jest
      .fn()
      .mockResolvedValueOnce(page([{ id: "a" }], "c1"))
      .mockRejectedValueOnce(new Error("503"))
      .mockResolvedValueOnce(page([{ id: "e" }], undefined));

    const { result } = renderHook(() => useCursorHistory<Row>({ fetchPage }));

    await waitFor(() => expect(result.current.items).toHaveLength(1));

    await act(async () => {
      await result.current.loadMore();
    });

    expect(result.current.error).toBeInstanceOf(Error);
    expect(result.current.error?.message).toBe("503");
    // The delivered rows survive the failure.
    expect(result.current.items.map((row) => row.id)).toEqual(["a"]);
    expect(result.current.hasMore).toBe(true);

    await act(async () => {
      await result.current.retry();
    });

    // Retry re-issued the failed page with the same cursor — no skip.
    expect(fetchPage).toHaveBeenNthCalledWith(3, "c1");
    expect(result.current.error).toBeNull();
    expect(result.current.items.map((row) => row.id)).toEqual(["a", "e"]);
  });

  it("restarts from the first page when the reset key changes", async () => {
    const fetchPage = jest
      .fn()
      .mockResolvedValueOnce(page([{ id: "a" }], "c1"))
      .mockResolvedValueOnce(page([{ id: "z" }], undefined));

    const { result, rerender } = renderHook(
      ({ resetKey }: { resetKey: string }) =>
        useCursorHistory<Row>({ fetchPage, resetKey }),
      { initialProps: { resetKey: "all" } },
    );

    await waitFor(() => expect(result.current.items).toHaveLength(1));

    rerender({ resetKey: "filtered" });

    await waitFor(() => expect(fetchPage).toHaveBeenNthCalledWith(2, undefined));
    await waitFor(() =>
      expect(result.current.items.map((row) => row.id)).toEqual(["z"]),
    );
  });
});
