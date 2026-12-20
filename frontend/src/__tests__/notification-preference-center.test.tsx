/**
 * Notification preference center (#445).
 *
 * Covers the externally observable contract of the unified per-channel
 * preference surface:
 *  - channels and email categories render from the GET payload;
 *  - toggling a channel issues exactly one PUT with the target payload and
 *    refreshes the rendered state from the PUT's echoed payload;
 *  - the mandatory account-security category renders as locked with the
 *    shared explanation and cannot be switched off;
 *  - a failed save surfaces an explicit retry affordance, and retrying
 *    re-issues the same PUT (idempotent server contract).
 */

import React from "react";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import { NotificationPreferenceCenter } from "@/components/notifications/NotificationPreferenceCenter";
import type { NotificationPreferencesPayload } from "@/lib/api";

const basePayload: NotificationPreferencesPayload = {
  channels: [
    { channel: "in_app", enabled: true },
    { channel: "push", enabled: false },
    { channel: "email", enabled: true },
  ],
  categories: [
    { category: "tournament_registration", subscribed: true, optional: true },
    { category: "match_result", subscribed: true, optional: true },
    { category: "account_security", subscribed: true, optional: false },
  ],
  mandatoryCategories: ["account_security"],
  mandatoryNotice:
    "Account-security notices are always delivered on every enabled channel and by email even when all optional categories are off; they cannot be disabled here.",
};

const mockGetPreferences = jest.fn();
const mockUpdateChannel = jest.fn();
const mockUpdateCategory = jest.fn();

jest.mock("@/lib/api", () => ({
  api: {
    getNotificationPreferences: (...args: unknown[]) => mockGetPreferences(...args),
    updateNotificationChannelPreference: (...args: unknown[]) => mockUpdateChannel(...args),
    updateNotificationCategoryPreference: (...args: unknown[]) => mockUpdateCategory(...args),
  },
}));

beforeEach(() => {
  jest.clearAllMocks();
  mockGetPreferences.mockResolvedValue({ ...basePayload });
});

describe("NotificationPreferenceCenter (#445)", () => {
  it("renders channel toggles and category opt-outs from the GET payload", async () => {
    render(<NotificationPreferenceCenter />);

    expect(await screen.findByRole("switch", { name: /push notifications/i })).toHaveAttribute(
      "aria-checked",
      "false",
    );
    expect(screen.getByRole("switch", { name: /in-app notifications/i })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(
      screen.getByRole("switch", { name: /tournament registration email/i }),
    ).toBeInTheDocument();
  });

  it("issues exactly one PUT for a channel toggle and renders the echoed state", async () => {
    const updated: NotificationPreferencesPayload = {
      ...basePayload,
      channels: basePayload.channels.map((c) =>
        c.channel === "push" ? { ...c, enabled: true } : c,
      ),
    };
    mockUpdateChannel.mockResolvedValueOnce(updated);

    render(<NotificationPreferenceCenter />);
    const pushToggle = await screen.findByRole("switch", { name: /push notifications/i });
    fireEvent.click(pushToggle);

    await waitFor(() => expect(mockUpdateChannel).toHaveBeenCalledTimes(1));
    expect(mockUpdateChannel).toHaveBeenCalledWith("push", true);
    expect(mockUpdateCategory).not.toHaveBeenCalled();

    await waitFor(() =>
      expect(screen.getByRole("switch", { name: /push notifications/i })).toHaveAttribute(
        "aria-checked",
        "true",
      ),
    );
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toMatch(
        /preference saved: push notifications enabled/i,
      ),
    );
  });

  it("locks the mandatory account-security category with the shared explanation", async () => {
    render(<NotificationPreferenceCenter />);

    const securityToggle = await screen.findByRole("switch", {
      name: /account security email/i,
    });
    expect(securityToggle).toBeDisabled();
    expect(securityToggle).toHaveAttribute("aria-checked", "true");
    expect(
      screen.getByText(/account-security notices are always delivered/i),
    ).toBeInTheDocument();

    fireEvent.click(securityToggle);
    expect(mockUpdateCategory).not.toHaveBeenCalled();
  });

  it("surfaces a save failure with an explicit retry that re-issues the same PUT", async () => {
    mockUpdateChannel
      .mockRejectedValueOnce(new Error("409: preference write failed"))
      .mockResolvedValueOnce({ ...basePayload });

    render(<NotificationPreferenceCenter />);
    const pushToggle = await screen.findByRole("switch", { name: /push notifications/i });
    fireEvent.click(pushToggle);

    // The visible error div appears alongside the accessible live region.
    // Query the paragraph that contains the message directly.
    await waitFor(() =>
      expect(
        screen.getByText(/failed to save preference: 409: preference write failed/i),
      ).toBeInTheDocument(),
    );

    fireEvent.click(screen.getByRole("button", { name: /retry saving preference/i }));
    await waitFor(() => expect(mockUpdateChannel).toHaveBeenCalledTimes(2));
    expect(mockUpdateChannel).toHaveBeenNthCalledWith(2, "push", true);
    // After a successful retry, the visible error message disappears.
    await waitFor(() =>
      expect(
        screen.queryByText(/failed to save preference: 409/i),
      ).not.toBeInTheDocument(),
    );
  });

  it("renders an explicit load retry when the initial GET fails", async () => {
    mockGetPreferences.mockRejectedValueOnce(new Error("401"));
    render(<NotificationPreferenceCenter />);

    // The <p role="alert"> shows the specific message; the AlertAnnouncer live
    // region shows the screen-reader announcement.
    await waitFor(() =>
      expect(
        screen.getByText(/could not load preferences: 401/i),
      ).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByRole("button", { name: /retry loading preferences/i }));
    await waitFor(() =>
      expect(screen.getByRole("switch", { name: /push notifications/i })).toBeInTheDocument(),
    );
  });
});
