import {
  LIVE_ANNOUNCEMENT_KEY,
  announcementBatchWindowMs,
  clearAnnouncementPreference,
  coalesceAnnouncements,
  isUrgentStatus,
  normalizeAnnouncementRate,
  readAnnouncementPreference,
  shouldAnnounce,
  staleDataMessage,
  statusTransitionMessage,
  summarizeStatusUpdates,
  urgentStatusMessage,
  writeAnnouncementPreference,
} from "@/lib/liveAnnouncements";

describe("accessible live announcements (#443)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("persists and normalizes the announcement rate", () => {
    expect(readAnnouncementPreference()).toBeNull();
    writeAnnouncementPreference("detailed");
    expect(readAnnouncementPreference()?.rate).toBe("detailed");
    expect(normalizeAnnouncementRate("essential")).toBe("essential");
    expect(normalizeAnnouncementRate("loud")).toBe("standard");
    expect(normalizeAnnouncementRate(undefined)).toBe("standard");
    clearAnnouncementPreference();
    expect(readAnnouncementPreference()).toBeNull();
    localStorage.setItem(LIVE_ANNOUNCEMENT_KEY, "{bad json");
    expect(readAnnouncementPreference()).toBeNull();
    localStorage.setItem(LIVE_ANNOUNCEMENT_KEY, JSON.stringify({ rate: "chatty" }));
    expect(readAnnouncementPreference()).toBeNull();
  });

  it("announces urgent changes at every rate and gates verbosity otherwise", () => {
    for (const rate of ["essential", "standard", "detailed"] as const) {
      expect(shouldAnnounce("urgent", rate)).toBe(true);
    }
    expect(shouldAnnounce("status", "essential")).toBe(false);
    expect(shouldAnnounce("status", "standard")).toBe(true);
    expect(shouldAnnounce("status", "detailed")).toBe(true);
    expect(shouldAnnounce("detail", "essential")).toBe(false);
    expect(shouldAnnounce("detail", "standard")).toBe(false);
    expect(shouldAnnounce("detail", "detailed")).toBe(true);
  });

  it("maps rates to batching windows so noisy bursts collapse", () => {
    expect(announcementBatchWindowMs("essential")).toBeGreaterThan(
      announcementBatchWindowMs("standard"),
    );
    expect(announcementBatchWindowMs("standard")).toBeGreaterThan(
      announcementBatchWindowMs("detailed"),
    );
  });

  it("coalesces duplicate and empty announcements", () => {
    expect(coalesceAnnouncements(["", "Score updated", "Score updated", " "]))
      .toEqual(["Score updated"]);
  });

  it("summarizes noisy update batches and caps their length", () => {
    const summary = summarizeStatusUpdates([
      "Score updated",
      "Score updated",
      "Round advanced",
      "Spectator joined",
      "Stream resumed",
      "Prize adjusted",
    ]);
    expect(summary).toContain("Updates:");
    expect(summary).toContain("Score updated");
    expect(summary).toContain("Round advanced");
    expect(summary).toContain("Spectator joined");
    expect(summary).toContain("2 more");
    expect(summarizeStatusUpdates([])).toBe("");
  });

  it("classifies urgent statuses and builds domain-aware messages", () => {
    expect(isUrgentStatus("disputed")).toBe(true);
    expect(isUrgentStatus("cancelled")).toBe(true);
    expect(isUrgentStatus("in_progress")).toBe(false);
    expect(isUrgentStatus(null)).toBe(false);
    expect(statusTransitionMessage("match", "in_progress")).toBe(
      "Match status changed to in progress.",
    );
    expect(statusTransitionMessage("tournament", "registration_open")).toBe(
      "Tournament status changed to registration open.",
    );
    expect(urgentStatusMessage("match", "disputed")).toContain("needs attention");
    expect(staleDataMessage("tournament", 42)).toContain("42s ago");
  });
});
