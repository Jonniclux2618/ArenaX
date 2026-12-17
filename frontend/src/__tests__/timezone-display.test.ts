import { formatEventInstant, getDstTransitionInfo, resolveEventTimeZone, isValidIanaTimeZone } from "@/lib/timezone";

describe("timezone display", () => {
  it("formats the same instant in different timezones with explicit label", () => {
    const date = "2026-03-08T01:30:00Z"; // around US DST spring forward
    const ny = formatEventInstant({ date, locale: "en-US", preference: { mode: "profile", timeZone: "America/New_York", updatedAt: new Date().toISOString() }, mode: "datetime" });
    const utc = formatEventInstant({ date, locale: "en-US", preference: { mode: "profile", timeZone: "UTC", updatedAt: new Date().toISOString() }, mode: "datetime" });
    expect(ny.timeZone).toBe("America/New_York");
    expect(utc.timeZone).toBe("UTC");
    expect(ny.text).not.toEqual(utc.text);
    expect(ny.text).toMatch(/(EST|EDT|GMT|UTC)/);
    expect(utc.text).toMatch(/UTC/);
  });

  it("prefers explicit event timezone over profile/browser", () => {
    const resolved = resolveEventTimeZone({
      preference: { mode: "profile", timeZone: "America/Los_Angeles", updatedAt: new Date().toISOString() },
      eventTimeZone: "Asia/Tokyo",
      fallback: "UTC",
    });
    expect(resolved).toBe("Asia/Tokyo");
  });

  it("falls back safely for invalid timezone", () => {
    expect(isValidIanaTimeZone("Not/A_Zone")).toBe(false);
    const resolved = resolveEventTimeZone({
      preference: { mode: "profile", timeZone: "Not/A_Zone" as any, updatedAt: new Date().toISOString() },
      eventTimeZone: "Also/Bad",
      fallback: "UTC",
    });
    expect(resolved).toBe("UTC");
  });

  it("reports DST boundary offset changes (US spring forward)", () => {
    // 2026-03-08 07:00:00Z is just after US DST jump (02:00 local -> 03:00 local)
    const info = getDstTransitionInfo("America/New_York", new Date("2026-03-08T07:00:00Z"));
    expect(info.crossesDstBoundary).toBe(true);
    expect(info.offsetMinutesBefore).not.toEqual(info.offsetMinutesAfter);
  });
});
