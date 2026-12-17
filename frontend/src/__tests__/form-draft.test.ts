import { clearFormDraft, detectDraftConflict, loadFormDraft, saveFormDraft } from "@/lib/drafts/formDraft";

describe("formDraft", () => {
  beforeEach(() => {
    localStorage.clear();
    jest.useRealTimers();
  });

  it("saves and loads a draft scoped to user/form/resource", () => {
    saveFormDraft({
      formKey: "profile.edit",
      userScope: "user-1",
      resourceId: "user-1",
      baseVersion: "v1",
      data: { username: "alice" },
      now: new Date("2026-03-17T00:00:00Z"),
      ttlMs: 60_000,
    });

    const loaded = loadFormDraft<{ username: string }>({
      formKey: "profile.edit",
      userScope: "user-1",
      resourceId: "user-1",
      now: new Date("2026-03-17T00:00:30Z"),
    });

    expect(loaded.status).toBe("ok");
    expect(loaded.draft?.data.username).toBe("alice");
    expect(loaded.draft?.baseVersion).toBe("v1");
  });

  it("expires drafts and does not return stale data", () => {
    saveFormDraft({
      formKey: "tournament.create",
      userScope: "user-1",
      resourceId: "new",
      data: { name: "Cup" },
      now: new Date("2026-03-17T00:00:00Z"),
      ttlMs: 60_000,
    });

    const loaded = loadFormDraft<{ name: string }>({
      formKey: "tournament.create",
      userScope: "user-1",
      resourceId: "new",
      now: new Date("2026-03-17T00:02:00Z"),
    });

    expect(loaded.status).toBe("expired");
    expect(loadFormDraft({ formKey: "tournament.create", userScope: "user-1", resourceId: "new" }).status).toBe("missing");
  });

  it("detects server-newer conflict", () => {
    saveFormDraft({
      formKey: "profile.edit",
      userScope: "user-1",
      resourceId: "user-1",
      baseVersion: "v1",
      data: { username: "local-name" },
      now: new Date("2026-03-17T00:00:00Z"),
    });
    const loaded = loadFormDraft<{ username: string }>({ formKey: "profile.edit", userScope: "user-1", resourceId: "user-1" });
    expect(loaded.status).toBe("ok");
    if (loaded.status !== "ok" || !loaded.draft) return;

    const conflict = detectDraftConflict({
      draft: loaded.draft,
      serverVersion: "v2",
      serverData: { username: "server-name" },
    });
    expect(conflict.reason).toBe("server_newer");
  });

  it("clears drafts explicitly", () => {
    saveFormDraft({ formKey: "f", userScope: "u", resourceId: "r", data: { a: 1 } });
    clearFormDraft({ formKey: "f", userScope: "u", resourceId: "r" });
    expect(loadFormDraft({ formKey: "f", userScope: "u", resourceId: "r" }).status).toBe("missing");
  });
});
