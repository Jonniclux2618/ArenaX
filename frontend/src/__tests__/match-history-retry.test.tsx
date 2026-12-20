/**
 * MatchHistory retry state (#447).
 *
 * The shared history list must expose an explicit, actionable retry when a
 * page load fails instead of silently stopping: the alert names the failure,
 * keeps the already-delivered rows, and the retry control re-issues the
 * failed load through the caller's callback.
 */

import React from "react";
import { render, screen, fireEvent } from "@testing-library/react";
import { MatchHistory } from "@/components/profile/MatchHistory";
import type { MatchWithPlayers } from "@/types/match";

const CURRENT_USER_ID = "user-1";

const matches: MatchWithPlayers[] = [
  {
    id: "m1",
    player1Id: CURRENT_USER_ID,
    player2Id: "user-2",
    player1Username: "CurrentUser",
    player2Username: "Opponent",
    winnerId: CURRENT_USER_ID,
    gameType: "chess",
    status: "completed",
    scorePlayer1: 1,
    scorePlayer2: 0,
    createdAt: "2024-01-01T00:00:00Z",
    completedAt: "2024-01-01T01:00:00Z",
  },
];

const retryLoadMore = jest.fn();

function renderHistory() {
  return render(
    <MatchHistory
      matches={matches}
      currentUserId={CURRENT_USER_ID}
      infiniteScroll
      onLoadMore={jest.fn()}
      hasMore
      loadError="503: upstream unavailable"
      onRetryLoadMore={retryLoadMore}
    />,
  );
}

describe("MatchHistory retry state (#447)", () => {
  it("renders an alert naming the failure alongside the delivered rows", () => {
    renderHistory();

    const alert = screen.getByRole("alert");
    expect(alert.textContent).toMatch(/failed to load more matches: 503/i);
    expect(alert.textContent).toMatch(/place in the list is preserved/i);
    // Already-delivered rows are still rendered.
    expect(screen.getByText(/vs opponent/i)).toBeInTheDocument();
  });

  it("re-issues the failed load through the retry control", () => {
    renderHistory();

    fireEvent.click(screen.getByRole("button", { name: /retry loading matches/i }));
    expect(retryLoadMore).toHaveBeenCalledTimes(1);
  });

  it("renders no retry region while loading succeeds", () => {
    render(
      <MatchHistory
        matches={matches}
        currentUserId={CURRENT_USER_ID}
        infiniteScroll
        onLoadMore={jest.fn()}
        hasMore={false}
      />,
    );

    expect(screen.queryByRole("alert")).toBeNull();
    expect(
      screen.getByText(/reached the end of your match history/i),
    ).toBeInTheDocument();
  });
});
