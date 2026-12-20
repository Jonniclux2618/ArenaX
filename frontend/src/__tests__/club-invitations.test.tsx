import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRouter } from "next/navigation";
import { useAuth } from "@/hooks/useAuth";
import { api } from "@/lib/api";
import ClubInvitationPage from "@/app/[locale]/clubs/invite/page";

jest.mock("next/navigation", () => ({
  useRouter: jest.fn(),
}));
jest.mock("@/hooks/useAuth", () => ({
  useAuth: jest.fn(),
}));
jest.mock("@/lib/api", () => ({
  api: {
    previewInvitation: jest.fn(),
    acceptInvitation: jest.fn(),
  },
}));

const mockRouter = { push: jest.fn(), replace: jest.fn() };
const mockPreview = jest.mocked(api.previewInvitation);
const mockAccept = jest.mocked(api.acceptInvitation);

beforeEach(() => {
  jest.clearAllMocks();
  sessionStorage.clear();
  jest.mocked(useRouter).mockReturnValue(mockRouter as never);
  window.history.replaceState({}, "", "/en/clubs/invite#token=secret-invite-token");
});

test("invite preview uses the fragment token and sign-in return path retains it", async () => {
  jest.mocked(useAuth).mockReturnValue({ user: null } as ReturnType<typeof useAuth>);
  mockPreview.mockResolvedValue({
    target: { kind: "club", id: "club-1", slug: "arena-club", name: "Arena Club" },
    expiresAt: "2026-12-27T00:00:00.000Z",
    remainingUses: 3,
  });

  render(<ClubInvitationPage />);

  expect(await screen.findByText(/Arena Club/)).toBeInTheDocument();
  expect(mockPreview).toHaveBeenCalledWith("secret-invite-token");
  expect(window.location.hash).toBe("");
  fireEvent.click(screen.getByRole("button", { name: "Sign in to continue" }));

  await waitFor(() => {
    expect(mockRouter.push).toHaveBeenCalledWith("/login?returnTo=%2Fen%2Fclubs%2Finvite");
  });
  expect(sessionStorage.getItem("pending-club-invitation-token")).toBe("secret-invite-token");
})

test("restores a pending invitation from same-tab storage after sign-in", async () => {
  jest.mocked(useAuth).mockReturnValue({ user: null } as ReturnType<typeof useAuth>);
  window.history.replaceState({}, "", "/en/clubs/invite");
  sessionStorage.setItem("pending-club-invitation-token", "secret-invite-token");
  mockPreview.mockResolvedValue({
    target: { kind: "club", id: "club-1", slug: "arena-club", name: "Arena Club" },
    expiresAt: "2026-12-27T00:00:00.000Z",
    remainingUses: 3,
  });

  render(<ClubInvitationPage />);

  expect(await screen.findByText(/Arena Club/)).toBeInTheDocument();
  expect(mockPreview).toHaveBeenCalledWith("secret-invite-token");
  expect(sessionStorage.getItem("pending-club-invitation-token")).toBeNull();
})

test("accepted event invitations redirect to their local event page", async () => {
  jest.mocked(useAuth).mockReturnValue({ user: { id: "user-1" } } as ReturnType<typeof useAuth>);
  mockPreview.mockResolvedValue({
    target: { kind: "event", id: "event-1", name: "Weekly Cup" },
    expiresAt: "2026-12-27T00:00:00.000Z",
    remainingUses: 1,
  });
  mockAccept.mockResolvedValue({
    alreadyMember: false,
    pendingApproval: false,
    target: { kind: "event", id: "event-1" },
    redirectPath: "/tournaments/event-1",
  });

  render(<ClubInvitationPage />);

  fireEvent.click(await screen.findByRole("button", { name: "Accept invitation" }));
  await waitFor(() => {
    expect(mockAccept).toHaveBeenCalledWith("secret-invite-token");
    expect(mockRouter.replace).toHaveBeenCalledWith("/tournaments/event-1");
  });
})
