/**
 * Unit tests for BracketSeedingEditor (#1092, #444).
 *
 * react-dnd's useDrag/useDrop require a DndProvider ancestor to mount at
 * all, so every render below is wrapped in one (HTML5Backend — jsdom
 * doesn't fire real drag events, but the keyboard path below exercises the
 * exact same `movePlayer` reducer a drop does, without needing a DnD test
 * backend).
 *
 * Covers:
 *  - moving a player from seed 1 to seed 3 via keyboard swaps positions in
 *    state (equivalent to "drag player from seed 1 to seed 3")
 *  - the drag-free flow announces pickup/move/save outcomes to assistive
 *    technology through live regions (#444)
 *  - the "Save Seeding" button opens an explicit confirmation dialog, and
 *    calls the seeding API with the new order only after the operator confirms
 *  - a failed save surfaces an error message and leaves the order unsaved
 *  - seeding is locked (no drag/keyboard controls) once the tournament is
 *    in_progress
 */

import React from "react";
import { render, screen, fireEvent, waitFor, act } from "@testing-library/react";
import { DndProvider } from "react-dnd";
import { HTML5Backend } from "react-dnd-html5-backend";
import { BracketSeedingEditor, isSeedingLocked } from "@/components/tournaments/BracketSeedingEditor";
import type { BracketPlayer } from "@/types/bracket";

const mockSaveSeeding = jest.fn();
jest.mock("@/lib/api", () => ({
  api: {
    saveTournamentSeeding: (...args: unknown[]) => mockSaveSeeding(...args),
  },
}));

const players: BracketPlayer[] = [
  { id: "p1", username: "Alpha", elo: 2000, seed: 1 },
  { id: "p2", username: "Bravo", elo: 1900, seed: 2 },
  { id: "p3", username: "Charlie", elo: 1800, seed: 3 },
  { id: "p4", username: "Delta", elo: 1700, seed: 4 },
];

function renderEditor(
  status: "draft" | "registration_open" | "registration_closed" | "in_progress" = "registration_open",
) {
  return render(
    <DndProvider backend={HTML5Backend}>
      <BracketSeedingEditor tournamentId="t1" tournamentStatus={status} players={players} />
    </DndProvider>,
  );
}

function pickUpAndMoveDown(slot: HTMLElement, times: number) {
  fireEvent.keyDown(slot, { key: "Enter" });
  for (let i = 0; i < times; i++) {
    fireEvent.keyDown(slot, { key: "ArrowDown" });
  }
}

describe("BracketSeedingEditor", () => {
  beforeEach(() => {
    mockSaveSeeding.mockClear();
    mockSaveSeeding.mockResolvedValue({ message: "ok" });
  });

  it("moves a player from seed 1 to seed 3 (keyboard equivalent of drag) and swaps positions in state", () => {
    renderEditor();

    const alphaSlot = screen.getByRole("option", { name: /seed 1: alpha/i });
    pickUpAndMoveDown(alphaSlot, 2); // seed 1 -> 2 -> 3

    expect(screen.getByRole("option", { name: /seed 3: alpha/i })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /seed 1: bravo/i })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /seed 2: charlie/i })).toBeInTheDocument();
  });

  it("disables Save Seeding until the order actually changes, then saves after confirm", async () => {
    renderEditor();

    const saveButton = screen.getByRole("button", { name: /save seeding/i });
    expect(saveButton).toBeDisabled();

    const alphaSlot = screen.getByRole("option", { name: /seed 1: alpha/i });
    pickUpAndMoveDown(alphaSlot, 2);

    expect(saveButton).not.toBeDisabled();
    // Open the confirmation dialog
    fireEvent.click(saveButton);
    // Confirm the save
    fireEvent.click(screen.getByRole("button", { name: /confirm seeding/i }));

    await waitFor(() => expect(mockSaveSeeding).toHaveBeenCalledTimes(1));
    expect(mockSaveSeeding).toHaveBeenCalledWith(
      "t1",
      expect.arrayContaining([
        expect.objectContaining({ playerId: "p1", seed: 3 }),
        expect.objectContaining({ playerId: "p2", seed: 1 }),
      ]),
    );
  });

  it("locks seeding once the tournament is in_progress", () => {
    renderEditor("in_progress");

    expect(screen.getByText(/seeding is locked/i)).toBeInTheDocument();
    expect(screen.queryByRole("option")).not.toBeInTheDocument();
  });

  // ─── Drag-free administration contract (#444) ─────────────────────────────

  it("announces keyboard pickup to assistive technology via the status region", async () => {
    renderEditor();
    const alphaSlot = screen.getByRole("option", { name: /seed 1: alpha/i });

    fireEvent.keyDown(alphaSlot, { key: "Enter" });

    // AriaLiveRegion clears then re-sets the message via a 50ms timeout; we
    // need to advance timers (or wait) so the region content is populated.
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toMatch(/picked up seed 1: alpha/i),
    );
  });

  it("announces moves to assistive technology via the status region", async () => {
    renderEditor();
    const alphaSlot = screen.getByRole("option", { name: /seed 1: alpha/i });
    // Pick up first
    fireEvent.keyDown(alphaSlot, { key: "Enter" });
    // Then move down one
    fireEvent.keyDown(alphaSlot, { key: "ArrowDown" });

    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toMatch(/moved alpha to seed 2/i),
    );
  });

  it("saves only after the operator confirms the explicit dialog", async () => {
    renderEditor();

    const alphaSlot = screen.getByRole("option", { name: /seed 1: alpha/i });
    pickUpAndMoveDown(alphaSlot, 2);

    fireEvent.click(screen.getByRole("button", { name: /save seeding/i }));

    // Confirmation gate: the mutation has not run yet.
    expect(mockSaveSeeding).not.toHaveBeenCalled();
    expect(screen.getByText(/apply the new seed order for 4 participants/i)).toBeInTheDocument();

    // Cancelling keeps the arrangement pending and never calls the API.
    fireEvent.click(screen.getByRole("button", { name: /^cancel$/i }));
    expect(mockSaveSeeding).not.toHaveBeenCalled();
    expect(screen.getByRole("option", { name: /seed 3: alpha/i })).toBeInTheDocument();

    // Confirm on the second open
    fireEvent.click(screen.getByRole("button", { name: /save seeding/i }));
    fireEvent.click(screen.getByRole("button", { name: /confirm seeding/i }));

    await waitFor(() => expect(mockSaveSeeding).toHaveBeenCalledTimes(1));
    // Status region announces success
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toMatch(/seeding saved/i),
    );
  });

  it("surfaces a failed save as a visible error and leaves the order for retry", async () => {
    mockSaveSeeding.mockRejectedValueOnce(new Error("409: bracket locked"));
    renderEditor();

    const alphaSlot = screen.getByRole("option", { name: /seed 1: alpha/i });
    pickUpAndMoveDown(alphaSlot, 2);

    fireEvent.click(screen.getByRole("button", { name: /save seeding/i }));
    fireEvent.click(screen.getByRole("button", { name: /confirm seeding/i }));

    await waitFor(() => expect(mockSaveSeeding).toHaveBeenCalledTimes(1));

    // Visible error paragraph contains the message
    await waitFor(() =>
      expect(screen.getByText(/409: bracket locked/i)).toBeInTheDocument(),
    );
    // The arrangement survives so the operator can retry.
    expect(screen.getByRole("option", { name: /seed 3: alpha/i })).toBeInTheDocument();
  });
});

describe("isSeedingLocked", () => {
  it("is unlocked during draft and registration", () => {
    expect(isSeedingLocked("draft")).toBe(false);
    expect(isSeedingLocked("registration_open")).toBe(false);
    expect(isSeedingLocked("registration_closed")).toBe(false);
  });

  it("is locked once the tournament is in progress or later", () => {
    expect(isSeedingLocked("in_progress")).toBe(true);
    expect(isSeedingLocked("completed")).toBe(true);
    expect(isSeedingLocked("cancelled")).toBe(true);
  });
});
