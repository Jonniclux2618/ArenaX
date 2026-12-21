import {
  BANDWIDTH_PREFERENCE_KEY,
  clearBandwidthPreference,
  describeDataFreshness,
  resolveBandwidthMode,
  resolveHeartbeatIntervalMs,
  resolveImageDeliveryPolicy,
  resolveRefreshIntervalMs,
  readBandwidthPreference,
  shouldReduceRequest,
  writeBandwidthPreference,
} from "@/lib/bandwidth";

describe("low-bandwidth mode (#442)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("persists and re-reads a bandwidth preference", () => {
    expect(readBandwidthPreference()).toBeNull();
    writeBandwidthPreference("low");
    const stored = readBandwidthPreference();
    expect(stored?.mode).toBe("low");
    clearBandwidthPreference();
    expect(readBandwidthPreference()).toBeNull();
  });

  it("ignores corrupted preferences instead of crashing", () => {
    localStorage.setItem(BANDWIDTH_PREFERENCE_KEY, "{not json");
    expect(readBandwidthPreference()).toBeNull();
    localStorage.setItem(BANDWIDTH_PREFERENCE_KEY, JSON.stringify({ mode: "turbo" }));
    expect(readBandwidthPreference()).toBeNull();
  });

  it("resolves auto mode from Save-Data and network hints", () => {
    expect(resolveBandwidthMode({ mode: "auto", updatedAt: "" }, { saveData: true })).toBe("low");
    expect(resolveBandwidthMode({ mode: "auto", updatedAt: "" }, { effectiveType: "2g" })).toBe("low");
    expect(resolveBandwidthMode({ mode: "auto", updatedAt: "" }, { effectiveType: "4g" })).toBe("standard");
    expect(resolveBandwidthMode({ mode: "low", updatedAt: "" })).toBe("low");
    expect(resolveBandwidthMode({ mode: "standard", updatedAt: "" })).toBe("standard");
  });

  it("keeps core refresh bounded and gentler than nonessential refresh", () => {
    expect(resolveRefreshIntervalMs("match_status", "standard")).toBe(5000);
    expect(resolveRefreshIntervalMs("match_status", "low")).toBe(10000);
    expect(resolveRefreshIntervalMs("tournament_status", "low")).toBe(20000);
    expect(resolveRefreshIntervalMs("leaderboards", "low")).toBe(60000);
    // Hard caps hold even if multipliers would push intervals higher.
    expect(resolveRefreshIntervalMs("match_status", "low")).toBeLessThanOrEqual(30000);
    expect(resolveRefreshIntervalMs("media", "low")).toBeLessThanOrEqual(300000);
    // Core flows still refresh more often than nonessential flows in low mode.
    expect(resolveRefreshIntervalMs("match_status", "low")).toBeLessThan(
      resolveRefreshIntervalMs("leaderboards", "low"),
    );
  });

  it("never reduces security-sensitive requests", () => {
    const protectedPaths = [
      "/api/auth/session",
      "/api/users/me",
      "/api/wallet/withdraw",
      "/api/matches/m-1/report",
      "/api/matches/m-1/dispute",
      "/api/tournaments/t-9/join",
      "/api/idempotency/config",
    ];
    for (const path of protectedPaths) {
      expect(shouldReduceRequest(path)).toBe(false);
    }
    expect(shouldReduceRequest("/api/leaderboards")).toBe(true);
    expect(shouldReduceRequest("/api/activity/feed")).toBe(true);
  });

  it("discloses stale core-flow data with explicit labels", () => {
    const now = Date.now();
    const waiting = describeDataFreshness("match_status", null, "low", now);
    expect(waiting.isStale).toBe(false);
    expect(waiting.label).toContain("first update");

    const fresh = describeDataFreshness("match_status", now - 5_000, "standard", now);
    expect(fresh.isStale).toBe(false);
    expect(fresh.label).toContain("Updated");

    const stale = describeDataFreshness("match_status", now - 120_000, "standard", now);
    expect(stale.isStale).toBe(true);
    expect(stale.label).toContain("out of date");

    // Low-bandwidth mode tolerates a longer bounded window before flagging.
    const lowTolerated = describeDataFreshness("match_status", now - 30_000, "low", now);
    expect(lowTolerated.isStale).toBe(false);
    const lowStale = describeDataFreshness("match_status", now - 90_000, "low", now);
    expect(lowStale.isStale).toBe(true);
  });

  it("reduces nonessential image delivery in low mode only", () => {
    const standard = resolveImageDeliveryPolicy("standard");
    const low = resolveImageDeliveryPolicy("low");
    expect(standard.fetchLqip).toBe(true);
    expect(low.fetchLqip).toBe(false);
    expect(low.maxWidth).toBeLessThan(standard.maxWidth);
    expect(low.quality).toBeLessThan(standard.quality);
  });

  it("keeps live socket heartbeats slower but bounded in low mode", () => {
    expect(resolveHeartbeatIntervalMs("standard")).toBe(25000);
    const low = resolveHeartbeatIntervalMs("low");
    expect(low).toBeGreaterThan(25000);
    expect(low).toBeLessThanOrEqual(60000);
  });
});
