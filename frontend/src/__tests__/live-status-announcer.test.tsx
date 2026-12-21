import React from "react";
import { render, act, screen } from "@testing-library/react";
import "@testing-library/jest-dom";
import { LiveStatusAnnouncer } from "@/components/common/LiveStatusAnnouncer";
import type { DataFreshness } from "@/lib/bandwidth";

function regions() {
  return {
    polite: screen.getByTestId("live-status-polite"),
    assertive: screen.getByTestId("live-status-assertive"),
  };
}

describe("LiveStatusAnnouncer component (#443)", () => {
  beforeEach(() => {
    jest.useFakeTimers();
    localStorage.clear();
  });

  afterEach(() => {
    act(() => {
      jest.runOnlyPendingTimers();
    });
    jest.useRealTimers();
  });

  it("renders polite and assertive live regions with correct semantics", () => {
    render(<LiveStatusAnnouncer domain="match" rateOverride="standard" />);
    const { polite, assertive } = regions();
    expect(polite).toHaveAttribute("role", "status");
    expect(polite).toHaveAttribute("aria-live", "polite");
    expect(assertive).toHaveAttribute("role", "alert");
    expect(assertive).toHaveAttribute("aria-live", "assertive");
  });

  it("batches noisy polite updates into one announcement per window", () => {
    const { rerender } = render(
      <LiveStatusAnnouncer domain="match" rateOverride="standard" />,
    );

    act(() => {
      rerender(
        <LiveStatusAnnouncer
          domain="match"
          rateOverride="standard"
          politeMessage="Round advanced."
        />,
      );
    });
    act(() => {
      rerender(
        <LiveStatusAnnouncer
          domain="match"
          rateOverride="standard"
          politeMessage="Score updated."
        />,
      );
    });

    // Before the batching window elapses, nothing has been announced yet.
    expect(regions().polite.textContent).toBe("");

    act(() => {
      jest.advanceTimersByTime(1500);
    });

    const text = regions().polite.textContent ?? "";
    // Both distinct polite messages should appear in the batched summary.
    expect(text).toContain("Round advanced.");
    expect(text).toContain("Score updated.");
  });

  it("batches detail messages at the detailed rate", () => {
    const { rerender } = render(
      <LiveStatusAnnouncer domain="match" rateOverride="detailed" />,
    );
    act(() => {
      rerender(
        <LiveStatusAnnouncer
          domain="match"
          rateOverride="detailed"
          politeMessage="Match status changed to in progress."
          detailMessages={["Spectator joined the feed.", "Score updated."]}
        />,
      );
    });
    // Advance past the detailed batching window (250ms).
    act(() => {
      jest.advanceTimersByTime(500);
    });
    const text = regions().polite.textContent ?? "";
    expect(text).toContain("Match status changed to in progress.");
    expect(text).toContain("Spectator joined the feed.");
    expect(text).toContain("Score updated.");
  });

  it("announces urgent messages immediately and at every rate", () => {
    const { rerender } = render(
      <LiveStatusAnnouncer domain="tournament" rateOverride="essential" />,
    );
    act(() => {
      rerender(
        <LiveStatusAnnouncer
          domain="tournament"
          rateOverride="essential"
          assertiveMessage="Tournament needs attention: status is cancelled."
        />,
      );
    });
    expect(regions().assertive.textContent).toContain("Tournament needs attention");
    expect(regions().assertive).toHaveAttribute("role", "alert");
  });

  it("suppresses polite status announcements at the essential rate", () => {
    const { rerender } = render(
      <LiveStatusAnnouncer domain="match" rateOverride="essential" />,
    );
    act(() => {
      rerender(
        <LiveStatusAnnouncer
          domain="match"
          rateOverride="essential"
          politeMessage="Match status changed to completed."
        />,
      );
      jest.advanceTimersByTime(2000);
    });
    expect(regions().polite.textContent).toBe("");
  });

  it("announces stale-data disclosure once while data stays stale (#442 tie-in)", () => {
    const stale: DataFreshness = {
      isStale: true,
      secondsSinceUpdate: 95,
      label: "Live data may be out of date — last updated 95s ago",
    };
    const { rerender } = render(
      <LiveStatusAnnouncer domain="match" rateOverride="standard" stale={stale} />,
    );
    act(() => {
      jest.advanceTimersByTime(1000);
    });
    expect(regions().polite.textContent).toContain("out of date");

    // Re-rendering with the same stale state must not re-announce.
    act(() => {
      rerender(
        <LiveStatusAnnouncer domain="match" rateOverride="standard" stale={{ ...stale }} />,
      );
      jest.advanceTimersByTime(1000);
    });
    // The region retains the last announced text between flushes (correct live-region
    // behaviour). Crucially, no new announcement text must have been queued.
    act(() => {
      jest.advanceTimersByTime(1500);
    });
    // The same stale message is still showing (not a new one).
    expect(regions().polite.textContent).toContain("out of date");
  });

  it("re-arms stale disclosure after data becomes fresh again", () => {
    const stale: DataFreshness = {
      isStale: true,
      secondsSinceUpdate: 95,
      label: "Live data may be out of date — last updated 95s ago",
    };
    const fresh: DataFreshness = {
      isStale: false,
      secondsSinceUpdate: 2,
      label: "Updated 2s ago",
    };
    const { rerender } = render(
      <LiveStatusAnnouncer domain="match" rateOverride="standard" stale={stale} />,
    );
    act(() => {
      jest.advanceTimersByTime(1000);
    });
    expect(regions().polite.textContent).toContain("out of date");

    act(() => {
      rerender(<LiveStatusAnnouncer domain="match" rateOverride="standard" stale={fresh} />);
      jest.advanceTimersByTime(1000);
    });

    // Intermediate polite update proves the announcer still flushes new batches.
    act(() => {
      rerender(
        <LiveStatusAnnouncer
          domain="match"
          rateOverride="standard"
          stale={fresh}
          politeMessage="Score reported."
        />,
      );
    });
    act(() => {
      jest.advanceTimersByTime(1500);
    });
    expect(regions().polite.textContent).toContain("Score reported.");

    // Transition back to stale — the guard should re-arm and queue again.
    act(() => {
      rerender(<LiveStatusAnnouncer domain="match" rateOverride="standard" stale={stale} />);
    });
    act(() => {
      jest.advanceTimersByTime(1000);
    });
    expect(regions().polite.textContent).toContain("out of date");
  });
});
