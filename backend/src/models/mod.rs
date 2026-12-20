// Core models
pub mod achievement;
pub mod analytics;
pub mod api_key;
pub mod batch;
pub mod club;
pub mod dispute;
pub mod experiment;
pub mod idempotency;
pub mod leaderboard;
pub mod privacy_deletion;
pub mod match_authority;
pub mod match_models;
pub mod matchmaker;
pub mod pagination;
pub mod reward_settlement;
pub mod social;
pub mod stellar_account;
pub mod stellar_transaction;
pub mod tournament;
pub mod tournament_finance;
pub mod user;
pub mod wallet;

// Re-export commonly used types - explicit to avoid ambiguity
pub use achievement::*;
pub use analytics::{
    AnalyticsEvent, AnalyticsEventRejection, IdentityLink, MetricCatalogEntry, QueryBudget,
};
// Explicit list (not `club::*`): the club module exposes several request/response
// DTOs whose names would collide with other modules' glob exports (e.g.
// `CreateClubRequest` vs. tournament requests), so we re-export the club
// contract surface explicitly.
pub use club::{
    AcknowledgeAnnouncementRequest, AnnouncementAcknowledgement, AnnouncementDelivery,
    AnnouncementDeliveryStatus, AnnouncementListResponse, AnnouncementStatus,
    AppealEvidenceScope, AppealStatus, AssignAppealReviewerRequest, CancelRsvpRequest,
    ClubActivitySummary, ClubAnnouncement, ClubEvent, ClubEventListResponse,
    ClubEventOverlapWarning, ClubEventResponse, ClubEventStatus, ClubEventVisibility,
    CreateAnnouncementRequest, CreateClubEventRequest, CreateMembershipAppealRequest,
    CreateMembershipDenialRequest, DecideMembershipAppealRequest, DecideMembershipDenialRequest,
    EventRsvp, EventRsvpResponse, EventRsvpStatus, ListClubEventsQuery, ListRsvpsQuery,
    MembershipAppeal, MembershipAppealDetail, MembershipAppealListResponse, MembershipDenial,
    MembershipDenialListResponse, NotificationPreference, NotificationPreferenceUpdate,
    RsvpEventRequest, UpdateAnnouncementRequest, UpdateClubEventRequest,
    UpdateNotificationPreferenceRequest,
};
// Explicit list (not `dispute::*`): `TicketStatus`/`CreateTicketRequest` are
// deliberately distinct names from match_models' `DisputeStatus`/
// `CreateDisputeRequest` to avoid a glob-export collision between the two
// unrelated dispute systems (see dispute.rs's module doc comment).
pub use dispute::{
    AddEvidenceRequest, AssignDisputeRequest, CreateTicketRequest, Dispute, DisputeAppeal,
    DisputeDetail, DisputeEvidence, DisputeHistoryEntry, EscalateDisputeRequest,
    EscalationLevel, ListDisputesQuery, RejectDisputeRequest, ResolveDisputeRequest,
    ReviewDisputeAppealRequest, SubmitDisputeAppealRequest, TicketStatus,
};
pub use experiment::*;
pub use idempotency::*;
pub use leaderboard::*;
pub use privacy_deletion::*;
pub use match_authority::*;
pub use match_models::{
    CreateDisputeRequest, DisputeListResponse, DisputeStatus, EloHistory, EloResponse,
    JoinMatchmakingRequest, Match, MatchDispute, MatchResponse, MatchResult, MatchScore,
    MatchStatus, MatchType, MatchmakingQueue, MatchmakingStatusResponse, PlayerInfo, QueueStatus,
    ReportScoreRequest, UserElo,
};
pub use matchmaker::{
    GameModeStats, GameQueueStats, JoinQueueRequest, JoinQueueResponse, LeaveQueueRequest,
    LeaveQueueResponse, MatchCandidate, MatchHistoryResponse, MatchmakingConfig,
    MatchmakingQueueResponse, MatchmakingStats, QueueEntry,
};
pub use pagination::{ApiResponse, PaginatedResponse, PaginationParams, DEFAULT_LIMIT, MAX_LIMIT};
pub use reward_settlement::*;
pub use social::*;
pub use stellar_account::{
    CreateStellarAccountRequest, StellarAccount, StellarAccountResponse, StellarAccountType,
};
pub use stellar_transaction::{
    CreateStellarTransactionRequest, StellarTransaction, StellarTransactionResponse,
    StellarTransactionStatus, StellarTransactionType,
};
pub use tournament::{
    BracketType, CreateTournamentRequest, JoinTournamentRequest, ParticipantStatus, PrizePool,
    RoundStatus, RoundType, Tournament, TournamentListResponse, TournamentMatch,
    TournamentParticipant, TournamentResponse, TournamentRound, TournamentStanding,
    TournamentStatus, TournamentType, TournamentVisibility, UpdateTournamentRequest,
};
pub use tournament_finance::*;
pub use user::*;
pub use wallet::{
    CreateWalletRequest, DepositRequest, PaymentMethod, PaymentProvider, Transaction,
    TransactionResponse, TransactionStatus, TransactionType, UpdateWalletRequest, Wallet,
    WalletBalance, WalletResponse, WithdrawalRequest,
};
