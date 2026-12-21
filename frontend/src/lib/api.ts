import { ApiResponse, ApiError } from "../types";
import {
  Tournament,
  CreateTournamentRequest,
  TournamentFilters,
} from "../types/tournament";
import { Club, ClubApplication, ClubFilters, ClubMembershipState } from "../types/club";
import {
  Match,
  MatchFilters,
  ReportScoreRequest,
} from "../types/match";
import {
  Proposal,
  CreateProposalDto,
} from "../types/governance";
import {
  Dispute,
  ResolveDisputePayload,
  AuditLog,
  AuditLogFilters,
  PaginatedAuditLogs,
  KycReview,
  KycFilters,
  ProcessKycPayload,
} from "../types/admin";
import {
  Achievement,
  PlayerAchievementsResponse,
  AchievementStats,
  AchievementUnlockedEvent,
  ShareAchievementResponse,
} from "../types/achievement";
import {
  LeaderboardResponse,
  PlayerRankResponse,
  RankHistory,
  SeasonalLeaderboard,
  LeaderboardStats,
} from "../types/leaderboard";
import {
  Friend,
  FriendRequest,
  Message,
  Conversation,
  Party,
  PartyInvite,
  OnlineStatus,
  FriendsListResponse,
  SocialUser,
} from "../types/social";
import { AuthApiError } from "./authErrors";
import { coordinateTokenRefresh } from "./authSessionSync";
import { API_BASE } from "./constants";
import { pinnedFetch } from "../api/certificatePinning";
import {
  ClubOnboarding,
  ClubPendingMembership,
  ClubParticipationReport,
  ClubRecoveryRequest,
  ClubSummary,
  InvitationAcceptance,
  InvitationPreview,
} from "@/types/club";

// ---------------------------------------------------------------------------
// ApiClient
//
// Tokens are stored exclusively in httpOnly cookies set by the server.
// This file never reads or writes localStorage / sessionStorage for auth.
// All fetch calls use `credentials: "include"` so the browser automatically
// attaches the auth_token and auth_refresh_token cookies.
// ---------------------------------------------------------------------------

class ApiClient {
  private baseURL: string;

  // Shared in-flight refresh promise so parallel 401s share a single call.
  private refreshPromise: Promise<number> | null = null;
  public isRefreshing = false;

  // Callback set by useAuth so the client can trigger logout + redirect when
  // a refresh attempt itself fails.
  private onAuthFailure?: () => void;

  constructor(baseURL: string = "/api") {
    this.baseURL = baseURL;
  }

  /** Called once by AuthProvider so the client knows how to log the user out. */
  setOnAuthFailure(callback: () => void): void {
    this.onAuthFailure = callback;
  }

  /**
   * Silently refresh the access token.
   *
   * The browser sends the `auth_refresh_token` cookie automatically.
   * The server validates it, rotates both cookies (access + refresh), and
   * returns `{ expires_in }`.
   *
   * Returns the new access token TTL in seconds (useful for scheduling the
   * next proactive refresh).  Multiple concurrent callers share one request.
   */
  async refreshAccessToken(): Promise<number> {
    if (this.refreshPromise) return this.refreshPromise;

    this.isRefreshing = true;
    this.refreshPromise = (async () => {
      return coordinateTokenRefresh(async () => {
        const url = `${this.baseURL}/auth/refresh`;
        const response = await pinnedFetch(url, {
          method: "POST",
          credentials: "include",
          headers: { "Content-Type": "application/json" },
          // No body needed — the refresh token arrives as a cookie.
          body: JSON.stringify({}),
        });

        if (!response.ok) {
          throw new Error("Refresh failed");
        }

        const data = await response.json() as { expires_in: number };
        return data.expires_in ?? 900;
      });
    })().finally(() => {
      this.isRefreshing = false;
      this.refreshPromise = null;
    });

    return this.refreshPromise;
  }

  private async request<T>(
    endpoint: string,
    options: RequestInit = {},
    _isRetry = false,
  ): Promise<T> {
    const url = `${this.baseURL}${endpoint}`;

    const headers: Record<string, string> = {
      "Content-Type": "application/json",
      ...(options.headers as Record<string, string>),
    };

    const response = await pinnedFetch(url, {
      ...options,
      headers,
      // Always include cookies — the httpOnly auth_token cookie carries the
      // JWT; no Authorization header is needed.
      credentials: "include",
    });

    // Intercept 401 — attempt a silent token refresh and retry once.
    if (response.status === 401 && !_isRetry) {
      try {
        await this.refreshAccessToken();
      } catch {
        // Refresh itself failed — session is unrecoverable.
        this.onAuthFailure?.();
        throw new Error("SESSION_EXPIRED");
      }
      return this.request<T>(endpoint, options, true);
    }

    if (!response.ok) {
      const errorData: ApiError = await response.json().catch(() => ({
        error: "Request failed",
        message: `HTTP ${response.status}`,
        code: "REQUEST_FAILED",
      }));
      throw new Error(errorData.message);
    }

    const data: ApiResponse<T> = await response.json();
    return data.data;
  }

  /**
   * Envelope-aware request for cursor-paginated history endpoints (#447).
   *
   * Unlike `request`, which unwraps `{ data }`, this returns the whole
   * pagination envelope so callers can read `nextCursor`. Error handling and
   * the silent 401 refresh/retry behave exactly like `request`.
   */
  private async requestEnvelope<T>(
    endpoint: string,
    options: RequestInit = {},
    _isRetry = false,
  ): Promise<T> {
    const url = `${this.baseURL}${endpoint}`;
    const headers: Record<string, string> = {
      "Content-Type": "application/json",
      ...(options.headers as Record<string, string>),
    };

    const response = await pinnedFetch(url, {
      ...options,
      headers,
      credentials: "include",
    });

    if (response.status === 401 && !_isRetry) {
      try {
        await this.refreshAccessToken();
      } catch {
        this.onAuthFailure?.();
        throw new Error("SESSION_EXPIRED");
      }
      return this.requestEnvelope<T>(endpoint, options, true);
    }

    if (!response.ok) {
      const errorData: ApiError = await response.json().catch(() => ({
        error: "Request failed",
        message: `HTTP ${response.status}`,
        code: "REQUEST_FAILED",
      }));
      throw new Error(errorData.message);
    }

    return (await response.json()) as T;
  }

  /**
   * Auth endpoints return `{ user, expires_in }` directly (no `.data` wrapper).
   * Tokens are delivered as httpOnly cookies — this method never sees them.
   */
  private async authRequest<T>(
    endpoint: string,
    options: RequestInit = {},
  ): Promise<T> {
    const url = `${this.baseURL}${endpoint}`;
    const headers: Record<string, string> = {
      "Content-Type": "application/json",
      ...(options.headers as Record<string, string>),
    };
    const response = await pinnedFetch(url, {
      ...options,
      headers,
      credentials: "include",
    });
    const json = await response.json().catch(() => ({}));
    if (!response.ok) {
      const body = json as {
        error?: string | { message?: string; code?: string | number };
        message?: string;
        code?: string | number;
      };
      const nestedError = typeof body.error === "object" ? body.error : null;
      const responseCode = nestedError?.code ?? body.code;
      const code = responseCode == null ? "UNKNOWN" : String(responseCode);
      const responseMessage =
        nestedError?.message ??
        (typeof body.error === "string" ? body.error : undefined) ??
        body.message ??
        `HTTP ${response.status}`;
      const message =
        endpoint === "/auth/login" && response.status === 401
          ? "Invalid email or password"
          : endpoint === "/auth/register" && response.status === 409
            ? "Unable to complete registration. Check your details and try again."
            : responseMessage;
      throw new AuthApiError(message, code);
    }
    return json as T;
  }

  // ── Auth ────────────────────────────────────────────────────────────────────

  /**
   * POST /api/auth/login
   *
   * Server sets `auth_token` + `auth_refresh_token` httpOnly cookies.
   * Response body: `{ user, expires_in }`.
   */
  async login(credentials: { email: string; password: string }) {
    return this.authRequest<{
      user: unknown;
      expires_in: number;
    }>("/auth/login", { method: "POST", body: JSON.stringify(credentials) });
  }

  /**
   * POST /api/auth/register
   *
   * Same cookie behaviour as login.
   * Response body: `{ user, expires_in }`.
   */
  async register(userData: {
    username: string;
    email: string;
    password: string;
  }) {
    return this.authRequest<{
      user: unknown;
      expires_in: number;
    }>("/auth/register", {
      method: "POST",
      body: JSON.stringify(userData),
    });
  }

  /**
   * POST /api/auth/logout
   *
   * Server blacklists the current access token and clears both cookies.
   */
  async logout() {
    return this.authRequest<{ message: string }>("/auth/logout", {
      method: "POST",
    });
  }

  /**
   * GET /api/auth/ws-token
   *
   * Returns a 60-second token for the initial WebSocket auth message.
   * Must be called immediately before opening the socket.
   */
  async getWsToken(): Promise<{ ws_token: string; expires_in: number }> {
    return this.authRequest<{ ws_token: string; expires_in: number }>(
      "/auth/ws-token",
    );
  }

  /** Check whether a username is available for registration/profile updates. */
  async checkUsernameAvailability(
    username: string,
    signal?: AbortSignal,
  ): Promise<{ available: boolean }> {
    return this.request<{ available: boolean }>(
      `/auth/check-username?username=${encodeURIComponent(username)}`,
      { signal },
    );
  }

  async verifyEmail(token: string) {
    return this.authRequest<{ message: string }>("/auth/verify-email", {
      method: "POST",
      body: JSON.stringify({ token }),
    });
  }

  async resendVerificationEmail(email: string) {
    return this.authRequest<{ message: string }>(
      "/auth/resend-verification-email",
      { method: "POST", body: JSON.stringify({ email }) },
    );
  }

  // ── User / Profile ───────────────────────────────────────────────────────────

  async getProfile() {
    return this.request<{
      id: string;
      username: string;
      email: string | null;
      is_verified: boolean;
      created_at: string;
      elo?: number;
      bio?: string;
      avatar?: string;
      global_rank?: number;
      current_streak?: number;
      wins?: number;
      losses?: number;
    }>("/users/me");
  }

  async updateProfile(data: {
    username?: string;
    bio?: string;
    avatar?: string;
    socialLinks?: {
      twitter?: string;
      discord?: string;
      twitch?: string;
      github?: string;
    };
  }) {
    return this.request<{
      id: string;
      username: string;
      email: string | null;
      is_verified: boolean;
      created_at: string;
      elo?: number;
      bio?: string;
      avatar?: string;
    }>("/users/me", {
      method: "PATCH",
      body: JSON.stringify(data),
    });
  }

  async getProfileStats() {
    return this.request<{
      elo: number;
      global_rank: number;
      wins: number;
      losses: number;
      win_rate: number;
      current_streak: number;
    }>("/users/me/stats");
  }

  async getJoinedTournaments() {
    return this.request<{ id: string }[]>("/users/me/tournaments");
  }

  /** Fetch the session detail used by the lobby page. */
  async getMatchSession(sessionId: string): Promise<{
    session_id: string;
    game_mode: string;
    status: string;
    players: Array<{
      id: string;
      username: string;
      elo_rating: number;
      avatar_url?: string;
      is_ready: boolean;
    }>;
    created_at: string;
  }> {
    return this.request(`/matchmaking/sessions/${sessionId}`);
  }

  /** Mark the current user as ready in a lobby session. */
  async readyUp(sessionId: string): Promise<{ success: boolean }> {
    return this.request(`/matchmaking/sessions/${sessionId}/ready`, {
      method: "POST",
    });
  }

  // ── Tournaments ──────────────────────────────────────────────────────────────

  async getTournaments(params?: TournamentFilters): Promise<Tournament[]> {
    const queryString = params
      ? "?" + new URLSearchParams(params as Record<string, string>)
      : "";
    return this.request<Tournament[]>(`/tournaments${queryString}`);
  }

  async getTournament(id: string): Promise<Tournament> {
    return this.request<Tournament>(`/tournaments/${id}`);
  }

  async createTournament(
    tournament: CreateTournamentRequest,
  ): Promise<Tournament> {
    return this.request<Tournament>("/tournaments", {
      method: "POST",
      body: JSON.stringify(tournament),
    });
  }

  async joinTournament(
    id: string,
    paymentMethod?: "fiat" | "arenax" | "xlm" | string,
    idempotencyKey?: string,
  ): Promise<{ message: string; transactionHash?: string }> {
    return this.request<{ message: string; transactionHash?: string }>(
      `/tournaments/${id}/register`,
      {
        method: "POST",
        headers: {
          ...(idempotencyKey && { "Idempotency-Key": idempotencyKey }),
        },
        body: JSON.stringify({
          ...(paymentMethod && { paymentMethod, payment_method: paymentMethod }),
          ...(idempotencyKey && { idempotencyKey }),
        }),
      },
    );
  }

  // ── Clubs ────────────────────────────────────────────────────────────────────

  async getClubs(filters: ClubFilters = {}): Promise<Club[]> {
    const params = new URLSearchParams();
    if (filters.search) params.set("search", filters.search);
    if (filters.gameId) params.set("gameId", filters.gameId);
    if (filters.rating !== undefined) params.set("rating", String(filters.rating));
    if (filters.recruitingOnly) params.set("recruitingOnly", "true");
    const queryString = params.toString();
    const query = queryString ? `?${queryString}` : "";
    return this.request<Club[]>(`/clubs${query}`);
  }

  async getClub(slug: string): Promise<Club> {
    return this.request<Club>(`/clubs/${encodeURIComponent(slug)}`);
  }

  async getClubMembership(clubId: string): Promise<ClubMembershipState> {
    return this.request<ClubMembershipState>(
      `/clubs/${encodeURIComponent(clubId)}/membership/me`,
    );
  }

  async applyToClub(clubId: string): Promise<ClubApplication> {
    return this.request<ClubApplication>(`/clubs/${encodeURIComponent(clubId)}/applications`, {
      method: "POST",
      body: JSON.stringify({}),
    });
  }

  async withdrawClubApplication(clubId: string): Promise<ClubApplication> {
    return this.request<ClubApplication>(`/clubs/${encodeURIComponent(clubId)}/applications/me`, {
      method: "DELETE",
    });
  }

  async leaveClub(clubId: string): Promise<ClubApplication> {
    return this.request<ClubApplication>(`/clubs/${encodeURIComponent(clubId)}/members/me`, {
      method: "DELETE",
    });
  }

  // ── Wallet / Payments ────────────────────────────────────────────────────────

  async initiateDeposit(
    data: {
      amount: number;
      currency: string;
      payment_method: string;
      idempotencyKey?: string;
    },
  ): Promise<{
    transaction_id: string;
    reference: string;
    status: string;
    amount: number;
    currency: string;
    payment_method: string;
    message: string;
    authorization_url?: string;
  }> {
    return this.request("/wallet/deposit", {
      method: "POST",
      headers: {
        ...(data.idempotencyKey && { "Idempotency-Key": data.idempotencyKey }),
      },
      body: JSON.stringify(data),
    });
  }

  async verifyDeposit(
    data: {
      reference: string;
      provider: string;
    },
  ): Promise<{
    status: "completed" | "failed" | "pending";
    verified: boolean;
    transaction?: unknown;
  }> {
    return this.request("/wallet/deposit/verify", {
      method: "POST",
      body: JSON.stringify(data),
    });
  }

  async initiateWithdrawal(
    data: {
      amount: number;
      currency: string;
      payment_method: string;
      destination: string;
      idempotencyKey?: string;
    },
  ): Promise<{
    transaction_id: string;
    reference: string;
    status: string;
    amount: number;
    currency: string;
    destination: string;
    payment_method: string;
    message: string;
  }> {
    return this.request("/wallet/withdraw", {
      method: "POST",
      headers: {
        ...(data.idempotencyKey && { "Idempotency-Key": data.idempotencyKey }),
      },
      body: JSON.stringify(data),
    });
  }

  /** Saves the admin-arranged bracket seed order (#1092). */
  async saveTournamentSeeding(
    id: string,
    seeding: { playerId: string; seed: number }[],
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/tournaments/${id}/seeding`, {
      method: "PUT",
      body: JSON.stringify({ seeding }),
    });
  }

  /**
   * POST /api/tournaments/{id}/preview-changes
   *
   * Dry-run diff between the published tournament snapshot and a proposed edit.
   * Returns a before/after diff for schedule, rules, and capacity, the count
   * of registered players, and whether the organizer must confirm before the
   * change is applied.
   *
   * Performs no mutation — safe to call repeatedly.
   */
  async previewTournamentChanges(
    id: string,
    request: import("../types/tournament").TournamentChangePreviewRequest,
  ): Promise<import("../types/tournament").TournamentChangePreview> {
    return this.request<import("../types/tournament").TournamentChangePreview>(
      `/tournaments/${id}/preview-changes`,
      {
        method: "POST",
        body: JSON.stringify(request),
      },
    );
  }

  // ── Matches ──────────────────────────────────────────────────────────────────

  async getMatches(params?: MatchFilters): Promise<Match[]> {
    const queryString = params
      ? "?" + new URLSearchParams(params as Record<string, string>)
      : "";
    return this.request<Match[]>(`/matches${queryString}`);
  }

  async getMatch(id: string): Promise<Match> {
    return this.request<Match>(`/matches/${id}`);
  }

  async reportMatchScore(
    id: string,
    result: ReportScoreRequest,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/matches/${id}/report`, {
      method: "POST",
      body: JSON.stringify(result),
    });
  }

  // ── Health ───────────────────────────────────────────────────────────────────

  async healthCheck() {
    return this.request("/health");
  }

  // ── Notifications ─────────────────────────────────────────────────────────────

  async getNotifications(params?: {
    offset?: number;
    limit?: number;
  }): Promise<
    Array<{
      id: string;
      type: string;
      title: string;
      message: string;
      link?: string;
      linkLabel?: string;
      read: boolean;
      createdAt: string;
    }>
  > {
    try {
      const query = new URLSearchParams();
      if (params?.offset !== undefined)
        query.set("offset", String(params.offset));
      if (params?.limit !== undefined) query.set("limit", String(params.limit));
      const qs = query.toString();
      return await this.request(`/notifications${qs ? `?${qs}` : ""}`);
    } catch {
      return [];
    }
  }

  async createNotification(data: {
    type: string;
    title: string;
    message: string;
    link?: string;
    linkLabel?: string;
  }) {
    return this.request("/notifications", {
      method: "POST",
      body: JSON.stringify(data),
    });
  }

  async markNotificationRead(id: string) {
    return this.request(`/notifications/${id}/read`, { method: "PATCH" });
  }

  async markAllNotificationsRead() {
    return this.request("/notifications/read-all", { method: "PATCH" });
  }

  async deleteNotification(id: string) {
    return this.request(`/notifications/${id}`, { method: "DELETE" });
  }

  // ── Notification preferences (issue #445) ────────────────────────────────────

  /** The caller's channel toggles plus email category opt-outs. */
  async getNotificationPreferences(): Promise<NotificationPreferencesPayload> {
    return this.request<NotificationPreferencesPayload>(
      "/notifications/preferences",
    );
  }

  /** Flip exactly one delivery channel; returns the full preference payload. */
  async updateNotificationChannelPreference(
    channel: NotificationChannelName,
    enabled: boolean,
  ): Promise<NotificationPreferencesPayload> {
    return this.request<NotificationPreferencesPayload>(
      "/notifications/preferences",
      { method: "PUT", body: JSON.stringify({ channel, enabled }) },
    );
  }

  /** Flip exactly one email category opt-out; returns the full payload. */
  async updateNotificationCategoryPreference(
    category: string,
    subscribed: boolean,
  ): Promise<NotificationPreferencesPayload> {
    return this.request<NotificationPreferencesPayload>(
      "/notifications/preferences",
      { method: "PUT", body: JSON.stringify({ category, subscribed }) },
    );
  }

  // ── Cursor-paginated history pages (issue #447) ─────────────────────────────

  /** Wallet transaction page. Cursor mode surfaces `nextCursor`. */
  async getWalletTransactionsPage(params?: {
    cursor?: string;
    limit?: number;
  }): Promise<CursorPage<WalletTransactionRecord>> {
    return this.requestEnvelope<CursorPage<WalletTransactionRecord>>(
      withHistoryParams("/wallet/transactions", params),
    );
  }

  /** Notification feed page. Cursor mode surfaces `nextCursor`. */
  async getNotificationsPage(params?: {
    cursor?: string;
    limit?: number;
  }): Promise<CursorPage<NotificationRecord>> {
    return this.requestEnvelope<CursorPage<NotificationRecord>>(
      withHistoryParams("/notifications", params),
    );
  }

  /** Reputation event history page. Cursor mode surfaces `nextCursor`. */
  async getReputationHistoryPage(
    userId: string,
    params?: { cursor?: string; limit?: number },
  ): Promise<CursorPage<ReputationHistoryRecord>> {
    return this.requestEnvelope<CursorPage<ReputationHistoryRecord>>(
      withHistoryParams(`/reputation/history/${userId}`, params),
    );
  }

  // ── Governance ───────────────────────────────────────────────────────────────

  async getProposals(): Promise<Proposal[]> {
    try {
      return await this.request<Proposal[]>("/governance");
    } catch {
      return [];
    }
  }

  async getProposal(id: string): Promise<Proposal> {
    return this.request<Proposal>(`/governance/${id}`);
  }

  async createProposal(data: CreateProposalDto): Promise<Proposal> {
    return this.request<Proposal>("/governance", {
      method: "POST",
      body: JSON.stringify(data),
    });
  }

  async startVoting(id: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/governance/${id}/start-voting`,
      { method: "POST" },
    );
  }

  async voteOnProposal(
    id: string,
    signature?: string,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/governance/${id}/vote`, {
      method: "POST",
      body: JSON.stringify({ signature }),
    });
  }

  async executeProposal(id: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/governance/${id}/execute`, {
      method: "POST",
    });
  }

  // ── Admin / Disputes ──────────────────────────────────────────────────────────

  async getDisputes(): Promise<Dispute[]> {
    return this.request<Dispute[]>("/admin/disputes");
  }

  async resolveDispute(
    id: string,
    data: ResolveDisputePayload,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/admin/disputes/${id}/resolve`, {
      method: "POST",
      body: JSON.stringify(data),
    });
  }

  async getActiveMatches(): Promise<
    import("../types/match").MatchWithPlayers[]
  > {
    try {
      return await this.request<import("../types/match").MatchWithPlayers[]>(
        "/matches?status=in_progress&mine=true",
      );
    } catch {
      return [];
    }
  }

  async getAuditLogs(params?: AuditLogFilters): Promise<PaginatedAuditLogs> {
    const queryString = params
      ? "?" + new URLSearchParams(params as Record<string, string>)
      : "";
    return this.request<PaginatedAuditLogs>(`/admin/audit-logs${queryString}`);
  }

  async getKycReviews(params?: KycFilters): Promise<KycReview[]> {
    const queryString = params
      ? "?" + new URLSearchParams(params as Record<string, string>)
      : "";
    return this.request<KycReview[]>(`/admin/kyc${queryString}`);
  }

  async getKycReview(id: string): Promise<KycReview> {
    return this.request<KycReview>(`/admin/kyc/${id}`);
  }

  async processKycReview(
    id: string,
    data: ProcessKycPayload,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/admin/kyc/${id}/process`, {
      method: "POST",
      body: JSON.stringify(data),
    });
  }

  // ── Social / Friends ──────────────────────────────────────────────────────────

  async getFriendsList(): Promise<FriendsListResponse> {
    return this.request<FriendsListResponse>("/v1/friends");
  }

  async getPendingFriendRequests(): Promise<FriendRequest[]> {
    return this.request<FriendRequest[]>("/v1/friends/requests");
  }

  async getSuggestedUsers(): Promise<SocialUser[]> {
    return this.request<SocialUser[]>("/v1/friends/suggested");
  }

  async addFriend(friendId: string): Promise<{ message: string }> {
    return this.request<{ message: string }>("/v1/friends/add", {
      method: "POST",
      body: JSON.stringify({ user_id: friendId }),
    });
  }

  async acceptFriendRequest(requestId: string): Promise<{ message: string }> {
    return this.request<{ message: string }>("/v1/friends/requests/accept", {
      method: "POST",
      body: JSON.stringify({ request_id: requestId }),
    });
  }

  async sendMessage(
    toUserId: string,
    content: string,
  ): Promise<Message> {
    return this.request<Message>("/v1/messages/send", {
      method: "POST",
      body: JSON.stringify({ to_user_id: toUserId, content }),
    });
  }

  async getConversations(): Promise<Conversation[]> {
    return this.request<Conversation[]>("/v1/messages/conversations");
  }

  async createParty(data: {
    name: string;
    description?: string;
    maxMembers?: number;
  }): Promise<Party> {
    return this.request<Party>("/v1/party/create", {
      method: "POST",
      body: JSON.stringify(data),
    });
  }

  /**
   * GET /v1/party/me
   *
   * Returns the current user's active party, or `null` when they are not
   * in one. Swallows failures (e.g. endpoint not yet deployed) so callers
   * can treat "no party" as a normal state.
   */
  async getMyParty(): Promise<Party | null> {
    try {
      return await this.request<Party | null>("/v1/party/me");
    } catch {
      return null;
    }
  }

  /** GET /v1/party/invites — pending party invitations for the current user. */
  async getPartyInvites(): Promise<PartyInvite[]> {
    try {
      return await this.request<PartyInvite[]>("/v1/party/invites");
    } catch {
      return [];
    }
  }

  /** POST /v1/party/invites/:id/accept — accept a party invitation. */
  async acceptPartyInvite(inviteId: string): Promise<Party> {
    return this.request<Party>(`/v1/party/invites/${inviteId}/accept`, {
      method: "POST",
    });
  }

  /** POST /v1/party/invites/:id/decline — decline a party invitation. */
  async declinePartyInvite(inviteId: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/v1/party/invites/${inviteId}/decline`,
      { method: "POST" },
    );
  }

  /** POST /v1/party/:id/invite — invite a user to the party. */
  async inviteToParty(
    partyId: string,
    userId: string,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/v1/party/${partyId}/invite`,
      {
        method: "POST",
        body: JSON.stringify({ user_id: userId }),
      },
    );
  }

  /** POST /v1/party/:id/kick — kick a member from the party (leader only). */
  async kickFromParty(
    partyId: string,
    userId: string,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/v1/party/${partyId}/kick`,
      {
        method: "POST",
        body: JSON.stringify({ user_id: userId }),
      },
    );
  }

  /** POST /v1/party/:id/leave — leave the party. */
  async leaveParty(partyId: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/v1/party/${partyId}/leave`, {
      method: "POST",
    });
  }

  /** POST /v1/party/:id/disband — disband the party (leader only). */
  async disbandParty(partyId: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/v1/party/${partyId}/disband`, {
      method: "POST",
    });
  }

  /** POST /v1/party/:id/ready — set the current user's ready state. */
  async setPartyReady(
    partyId: string,
    isReady: boolean,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(`/v1/party/${partyId}/ready`, {
      method: "POST",
      body: JSON.stringify({ is_ready: isReady }),
    });
  }

  /** POST /v1/party/:id/voice-chat — toggle the party voice chat channel. */
  async togglePartyVoiceChat(partyId: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/v1/party/${partyId}/voice-chat`,
      { method: "POST" },
    );
  }

  async getOnlineStatus(userId: string): Promise<OnlineStatus> {
    return this.request<OnlineStatus>(`/v1/status/${userId}`);
  }

  // ── Achievements ───────────────────────────────────────────────────────────────

  async getAchievements(): Promise<Achievement[]> {
    return this.request<Achievement[]>("/v1/achievements");
  }

  async getPlayerAchievements(
    playerId: string,
  ): Promise<PlayerAchievementsResponse> {
    return this.request<PlayerAchievementsResponse>(
      `/v1/achievements/player/${playerId}`,
    );
  }

  async getAchievementStats(
    achievementId: string,
  ): Promise<AchievementStats> {
    return this.request<AchievementStats>(
      `/v1/achievements/${achievementId}/stats`,
    );
  }

  async updateAchievementProgress(
    achievementId: string,
    progress: number,
  ): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/v1/achievements/${achievementId}/progress`,
      {
        method: "POST",
        body: JSON.stringify({ progress }),
      },
    );
  }

  async shareAchievement(
    achievementId: string,
  ): Promise<ShareAchievementResponse> {
    return this.request<ShareAchievementResponse>(
      `/v1/achievements/${achievementId}/share`,
      { method: "POST" },
    );
  }

  async checkAchievements(
    eventType: string,
    eventData: Record<string, unknown>,
  ): Promise<AchievementUnlockedEvent[]> {
    return this.request<AchievementUnlockedEvent[]>("/v1/achievements/check", {
      method: "POST",
      body: JSON.stringify({ event_type: eventType, event_data: eventData }),
    });
  }

  // ── Matchmaking / ELO ────────────────────────────────────────────────────────────

  /** GET /api/matchmaking/elo/:game?from=X&to=Y (#1096). */
  async getEloHistory(
    game: string,
    from?: string,
    to?: string,
  ): Promise<{ date: string; elo: number }[]> {
    const params = new URLSearchParams();
    if (from) params.set("from", from);
    if (to) params.set("to", to);
    const qs = params.toString();
    return this.request<{ date: string; elo: number }[]>(
      `/matchmaking/elo/${encodeURIComponent(game)}${qs ? `?${qs}` : ""}`,
    );
  }

  // ── Leaderboards ───────────────────────────────────────────────────────────────

  async getLeaderboard(
    category: string,
    limit = 100,
    offset = 0,
    season?: string,
    search?: string,
  ): Promise<LeaderboardResponse> {
    const params = new URLSearchParams({
      limit: String(limit),
      offset: String(offset),
    });
    if (season) params.set("season", season);
    if (search) params.set("search", search);
    return this.request<LeaderboardResponse>(
      `/v1/leaderboards/${category}?${params.toString()}`,
    );
  }

  async getSeasonalLeaderboard(
    category: string,
    season: string,
    limit = 100,
    offset = 0,
  ): Promise<SeasonalLeaderboard> {
    const params = new URLSearchParams({
      limit: String(limit),
      offset: String(offset),
    });
    return this.request<SeasonalLeaderboard>(
      `/v1/leaderboards/${category}/season/${season}?${params.toString()}`,
    );
  }

  async getPlayerRank(
    category: string,
    playerId: string,
  ): Promise<PlayerRankResponse> {
    return this.request<PlayerRankResponse>(
      `/v1/leaderboards/${category}/player/${playerId}`,
    );
  }

  async getRankHistory(
    category: string,
    playerId: string,
    days = 30,
  ): Promise<RankHistory> {
    return this.request<RankHistory>(
      `/v1/leaderboards/${category}/history/${playerId}?days=${days}`,
    );
  }

  async getLeaderboardStats(category: string): Promise<LeaderboardStats> {
    return this.request<LeaderboardStats>(
      `/v1/leaderboards/${category}/stats`,
    );
  }

  async refreshLeaderboard(category: string): Promise<{ message: string }> {
    return this.request<{ message: string }>(
      `/v1/leaderboards/${category}/refresh`,
      { method: "POST" },
    );
  }

  // ── Clubs, invitations, and succession ──────────────────────────────────────

  async createClub(name: string): Promise<ClubSummary> {
    return this.request<ClubSummary>("/v1/clubs", {
      method: "POST",
      body: JSON.stringify({ name }),
    });
  }

  async getMyClubs(): Promise<ClubSummary[]> {
    return this.request<ClubSummary[]>("/v1/clubs/mine");
  }

  async getClubOnboarding(clubId: string): Promise<ClubOnboarding> {
    return this.request<ClubOnboarding>(
      `/v1/clubs/${encodeURIComponent(clubId)}/onboarding`,
    );
  }

  async updateClubOnboarding(
    clubId: string,
    update: {
      name?: string;
      description?: string | null;
      rules?: string | null;
      safetySettings?: {
        visibility?: "PUBLIC" | "INVITE_ONLY";
        requireApproval?: boolean;
      };
      completedSteps?: Partial<Record<"profile" | "rules" | "safety", boolean>>;
    },
  ): Promise<ClubOnboarding> {
    return this.request<ClubOnboarding>(
      `/v1/clubs/${encodeURIComponent(clubId)}/onboarding`,
      { method: "PATCH", body: JSON.stringify(update) },
    );
  }

  async publishClub(clubId: string): Promise<ClubSummary> {
    return this.request<ClubSummary>(
      `/v1/clubs/${encodeURIComponent(clubId)}/publish`,
      { method: "POST" },
    );
  }

  async getPendingClubMemberships(clubId: string): Promise<ClubPendingMembership[]> {
    return this.request<ClubPendingMembership[]>(
      `/v1/clubs/${encodeURIComponent(clubId)}/memberships/pending`,
    );
  }

  async reviewClubMembership(
    clubId: string,
    userId: string,
    approve: boolean,
  ): Promise<ClubPendingMembership> {
    return this.request<ClubPendingMembership>(
      `/v1/clubs/${encodeURIComponent(clubId)}/memberships/${encodeURIComponent(userId)}/review`,
      { method: "POST", body: JSON.stringify({ approve }) },
    );
  }

  async createInvitationLink(input: {
    targetType: "CLUB" | "TOURNAMENT";
    targetId: string;
    expiresInHours?: number;
    maxUses?: number;
  }): Promise<{
    id: string;
    token: string;
    targetType: "CLUB" | "TOURNAMENT";
    expiresAt: string;
    maxUses: number;
  }> {
    return this.request("/v1/invitations", {
      method: "POST",
      body: JSON.stringify(input),
    });
  }

  async revokeInvitationLink(invitationId: string): Promise<{ revoked: boolean }> {
    return this.request<{ revoked: boolean }>(
      `/v1/invitations/${encodeURIComponent(invitationId)}`,
      { method: "DELETE" },
    );
  }

  async previewInvitation(token: string): Promise<InvitationPreview> {
    return this.request<InvitationPreview>("/v1/invitations/preview", {
      method: "POST",
      body: JSON.stringify({ token }),
    });
  }

  async acceptInvitation(token: string): Promise<InvitationAcceptance> {
    return this.request<InvitationAcceptance>("/v1/invitations/accept", {
      method: "POST",
      body: JSON.stringify({ token }),
    });
  }

  async getClubParticipationReport(
    clubId: string,
    days: 7 | 30 | 90 = 30,
  ): Promise<ClubParticipationReport> {
    return this.request<ClubParticipationReport>(
      `/v1/clubs/${encodeURIComponent(clubId)}/reports/participation?days=${days}`,
    );
  }

  async requestClubRecovery(
    clubId: string,
    reason: string,
  ): Promise<ClubRecoveryRequest> {
    return this.request<ClubRecoveryRequest>(
      `/v1/clubs/${encodeURIComponent(clubId)}/recovery-requests`,
      { method: "POST", body: JSON.stringify({ reason }) },
    );
  }

  async getClubRecoveryRequests(clubId: string): Promise<ClubRecoveryRequest[]> {
    return this.request<ClubRecoveryRequest[]>(
      `/v1/clubs/${encodeURIComponent(clubId)}/recovery-requests`,
    );
  }

  async reviewClubRecovery(
    clubId: string,
    requestId: string,
    decision: "APPROVE" | "REJECT",
    reason?: string,
  ): Promise<ClubRecoveryRequest> {
    return this.request<ClubRecoveryRequest>(
      `/v1/clubs/${encodeURIComponent(clubId)}/recovery-requests/${encodeURIComponent(requestId)}/reviews`,
      { method: "POST", body: JSON.stringify({ decision, reason }) },
    );
  }

  async completeClubRecovery(
    clubId: string,
    requestId: string,
  ): Promise<ClubRecoveryRequest> {
    return this.request<ClubRecoveryRequest>(
      `/v1/clubs/${encodeURIComponent(clubId)}/recovery-requests/${encodeURIComponent(requestId)}/complete`,
      { method: "POST" },
    );
  }

  // ── Settings ──────────────────────────────────────────────────────────────────

  async getSettings(): Promise<any> {
    return this.request("/users/me/settings");
  }

  async updateSettings(data: any): Promise<any> {
    return this.request("/users/me/settings", {
      method: "PATCH",
      body: JSON.stringify(data),
    });
  }
}

export const api = new ApiClient();

// ─── Cursor pagination + notification preference contracts ─────────────────────

/** Builds a history-endpoint query string with optional cursor and limit. */
function withHistoryParams(
  endpoint: string,
  params?: { cursor?: string; limit?: number },
): string {
  const query = new URLSearchParams();
  if (params?.cursor) query.set("cursor", params.cursor);
  if (params?.limit !== undefined) query.set("limit", String(params.limit));
  const qs = query.toString();
  return qs ? `${endpoint}?${qs}` : endpoint;
}

/** Channel names accepted by the notification preference center (#445). */
export type NotificationChannelName = "in_app" | "push" | "email";

export interface NotificationChannelPreference {
  channel: NotificationChannelName;
  enabled: boolean;
}

export interface NotificationCategoryPreference {
  category: string;
  subscribed: boolean;
  optional: boolean;
}

export interface NotificationPreferencesPayload {
  channels: NotificationChannelPreference[];
  categories: NotificationCategoryPreference[];
  mandatoryCategories: string[];
  mandatoryNotice: string;
}

/** Envelope returned by cursor-capable history endpoints (#447). */
export interface CursorPage<T> {
  data: T[];
  total?: number;
  page?: number;
  limit?: number;
  /** Present only in cursor mode when more rows may exist. */
  nextCursor?: string | null;
}

/** Wallet transaction record as serialized by `GET /api/wallet/transactions`. */
export interface WalletTransactionRecord {
  id: string;
  transaction_type: string;
  /** Exact decimal string paired with `currency`. */
  amount: string;
  currency: string;
  status: string;
  reference: string;
  description?: string | null;
  stellar_transaction_id?: string | null;
  created_at: string;
  completed_at?: string | null;
}

/** Notification record as serialized by the notifications feed. */
export interface NotificationRecord {
  id: string;
  type: string;
  title: string;
  message: string;
  link?: string | null;
  linkLabel?: string | null;
  read: boolean;
  createdAt: string;
}

/** Reputation event record as serialized by the reputation history feed. */
export interface ReputationHistoryRecord {
  id: string;
  user_id: string;
  event_type: string;
  skill_delta: number;
  fair_play_delta: number;
  match_id?: string | null;
  transaction_hash?: string | null;
  created_at: string;
}
