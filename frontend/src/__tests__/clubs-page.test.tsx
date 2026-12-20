import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { api } from "@/lib/api";
import ClubsPage from "@/app/[locale]/clubs/page";

jest.mock("@/lib/api", () => ({
  api: {
    getClubs: jest.fn(),
    applyToClub: jest.fn(),
  },
}));

const getClubs = jest.mocked(api.getClubs);

describe("clubs discovery page", () => {
  beforeEach(() => {
    jest.clearAllMocks();
  });

  it("announces an accessible empty state", async () => {
    getClubs.mockResolvedValue([]);

    render(<ClubsPage />);

    expect(await screen.findByText(/No clubs match these filters/)).toBeInTheDocument();
  });

  it("shows a failure message and allows retry", async () => {
    getClubs.mockRejectedValueOnce(new Error("network unavailable")).mockResolvedValueOnce([]);

    render(<ClubsPage />);

    expect(await screen.findByRole("alert")).toHaveTextContent("Clubs could not be loaded");
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    await waitFor(() => expect(getClubs).toHaveBeenCalledTimes(2));
    expect(await screen.findByText(/No clubs match these filters/)).toBeInTheDocument();
  });
});
