#![allow(dead_code)]

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Tournament {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub game: String, // Changed from game_type for consistency
    pub max_participants: i32,
    pub entry_fee: i64, // Changed from Decimal for database compatibility
    pub entry_fee_currency: String,
    pub prize_pool: i64, // Changed from Decimal
    pub prize_pool_currency: String,
    pub status: TournamentStatus,
    pub start_time: DateTime<Utc>,
    pub end_time: Option<DateTime<Utc>>,
    pub registration_deadline: DateTime<Utc>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub bracket_type: BracketType,
    pub rules: Option<String>,
    pub min_skill_level: Option<i32>, // For skill-based matchmaking
    pub max_skill_level: Option<i32>,
    pub cleaned_up_at: Option<DateTime<Utc>>,
    /// IANA timezone identifier used for organizer-facing display.
    pub timezone: String,
    /// UTC offset (seconds) captured at scheduling time for display.
    pub display_utc_offset_seconds: i32,
}

/// Immutable snapshot of the tournament rules a participant accepted at
/// registration. Lifecycle transitions and settlement MUST read from this
/// snapshot rather than the mutable `Tournament` row so that later edits to
/// tournament settings cannot retroactively change participant obligations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TournamentRulesSnapshot {
    /// Bumped whenever the snapshot schema or hashing changes.
    pub version: u32,
    /// Stable content hash over the canonical snapshot payload.
    pub hash: String,
    pub format: SnapshotFormatTerms,
    pub scoring: SnapshotScoringTerms,
    pub eligibility: SnapshotEligibilityTerms,
    pub timing: SnapshotTimingTerms,
    pub fee: SnapshotFeeTerms,
    pub payout: SnapshotPayoutTerms,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotFormatTerms {
    pub game: String,
    pub bracket_type: String,
    pub max_participants: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotScoringTerms {
    pub rules: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotEligibilityTerms {
    pub min_skill_level: Option<i32>,
    pub max_skill_level: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotTimingTerms {
    pub start_time: DateTime<Utc>,
    pub end_time: Option<DateTime<Utc>>,
    pub registration_deadline: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotFeeTerms {
    pub entry_fee: i64,
    pub entry_fee_currency: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotPayoutTerms {
    pub prize_pool: i64,
    pub prize_pool_currency: String,
}

/// Current snapshot schema version.
pub const RULES_SNAPSHOT_VERSION: u32 = 1;

impl TournamentRulesSnapshot {
    /// Build a snapshot from the current tournament row, computing the stable
    /// content hash over the canonical payload.
    pub fn capture(tournament: &Tournament) -> Self {
        let mut snapshot = Self {
            version: RULES_SNAPSHOT_VERSION,
            hash: String::new(),
            format: SnapshotFormatTerms {
                game: tournament.game.clone(),
                bracket_type: tournament.bracket_type.to_string(),
                max_participants: tournament.max_participants,
            },
            scoring: SnapshotScoringTerms {
                rules: tournament.rules.clone(),
            },
            eligibility: SnapshotEligibilityTerms {
                min_skill_level: tournament.min_skill_level,
                max_skill_level: tournament.max_skill_level,
            },
            timing: SnapshotTimingTerms {
                start_time: tournament.start_time,
                end_time: tournament.end_time,
                registration_deadline: tournament.registration_deadline,
            },
            fee: SnapshotFeeTerms {
                entry_fee: tournament.entry_fee,
                entry_fee_currency: tournament.entry_fee_currency.clone(),
            },
            payout: SnapshotPayoutTerms {
                prize_pool: tournament.prize_pool,
                prize_pool_currency: tournament.prize_pool_currency.clone(),
            },
        };
        snapshot.hash = snapshot.compute_hash();
        snapshot
    }

    /// Deterministic hash over the canonical snapshot payload (excluding the
    /// hash field itself). Used to detect drift and to key re-consent flows.
    pub fn compute_hash(&self) -> String {
        let canonical = serde_json::json!({
            "version": self.version,
            "format": self.format,
            "scoring": self.scoring,
            "eligibility": self.eligibility,
            "timing": self.timing,
            "fee": self.fee,
            "payout": self.payout,
        });
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let digest = Sha256::digest(&bytes);
        format!("{:x}", digest)
    }

    /// Verify the stored hash still matches the payload (tamper/drift check).
    pub fn verify(&self) -> bool {
        self.hash == self.compute_hash()
    }

    /// True when the live tournament settings differ from the accepted
    /// snapshot, meaning a versioned re-consent flow is required.
    pub fn differs_from(&self, tournament: &Tournament) -> bool {
        let current = Self::capture(tournament);
        current.compute_hash() != self.compute_hash()
    }
}

/// Read-only dry-run preview of a proposed tournament configuration.
///
/// Produced by [`TournamentConfigPreview::preview`], which reuses the same
/// validation rules and bracket/fee calculation as the server-side create
/// path. A preview performs no reservation, payment, notification, or
/// persistent mutation — it only reports what the create path would do.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TournamentConfigPreview {
    /// True when the proposed configuration would pass create-path validation.
    pub valid: bool,
    /// Human-readable validation errors (empty when `valid`).
    pub errors: Vec<String>,
    /// Bracket shape the create path would generate (None when invalid).
    pub bracket: Option<BracketPreview>,
    /// Fee/payout calculation the create path would apply (None when invalid).
    pub fees: Option<FeePreview>,
    /// Rules snapshot the create path would capture for this configuration.
    pub rules_snapshot: Option<TournamentRulesSnapshot>,
}

/// Bracket shape implied by a configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BracketPreview {
    pub bracket_type: String,
    /// Number of participant slots the bracket is sized for.
    pub capacity: i32,
    /// Number of rounds in the bracket.
    pub rounds: u32,
    /// Number of byes required to fill the bracket to a power of two.
    pub byes: u32,
}

/// Fee and payout implications of a configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeePreview {
    pub entry_fee: i64,
    pub entry_fee_currency: String,
    /// Total entry fees collected at full capacity.
    pub gross_entry_fees: i64,
    pub prize_pool: i64,
    pub prize_pool_currency: String,
}

impl TournamentConfigPreview {
    /// Compute a dry-run preview for a proposed configuration.
    ///
    /// This is the canonical preview entry point: it applies the same
    /// validation rules and bracket/fee calculation as the server-side create
    /// path, and performs no reservation, payment, notification, or persistent
    /// mutation.
    pub fn preview(tournament: &Tournament) -> Self {
        let errors = Self::validate_config(tournament);
        if !errors.is_empty() {
            return Self {
                valid: false,
                errors,
                bracket: None,
                fees: None,
                rules_snapshot: None,
            };
        }

        Self {
            valid: true,
            errors: Vec::new(),
            bracket: Some(Self::compute_bracket(tournament)),
            fees: Some(Self::compute_fees(tournament)),
            rules_snapshot: Some(TournamentRulesSnapshot::capture(tournament)),
        }
    }

    /// Validation rules shared with the server-side create path.
    fn validate_config(tournament: &Tournament) -> Vec<String> {
        let mut errors = Vec::new();

        if tournament.name.trim().is_empty() {
            errors.push("name must not be empty".to_string());
        }
        if tournament.game.trim().is_empty() {
            errors.push("game must not be empty".to_string());
        }
        if tournament.max_participants < 2 {
            errors.push("max_participants must be at least 2".to_string());
        }
        if tournament.entry_fee < 0 {
            errors.push("entry_fee must not be negative".to_string());
        }
        if tournament.prize_pool < 0 {
            errors.push("prize_pool must not be negative".to_string());
        }
        if tournament.entry_fee_currency.trim().is_empty() {
            errors.push("entry_fee_currency must not be empty".to_string());
        }
        if tournament.prize_pool_currency.trim().is_empty() {
            errors.push("prize_pool_currency must not be empty".to_string());
        }
        if tournament.registration_deadline >= tournament.start_time {
            errors.push("registration_deadline must be before start_time".to_string());
        }
        if let Some(end_time) = tournament.end_time {
            if end_time <= tournament.start_time {
                errors.push("end_time must be after start_time".to_string());
            }
        }
        if let (Some(min), Some(max)) =
            (tournament.min_skill_level, tournament.max_skill_level)
        {
            if min > max {
                errors.push("min_skill_level must not exceed max_skill_level".to_string());
            }
        }

        errors
    }

    /// Bracket shape calculation shared with the server-side create path.
    fn compute_bracket(tournament: &Tournament) -> BracketPreview {
        let capacity = tournament.max_participants;
        let (rounds, byes) = match tournament.bracket_type {
            BracketType::SingleElimination | BracketType::DoubleElimination => {
                let size = (capacity as u32).next_power_of_two();
                let rounds = size.trailing_zeros();
                let byes = size - capacity as u32;
                (rounds, byes)
            }
            BracketType::RoundRobin => {
                let rounds = if capacity > 1 { capacity as u32 - 1 } else { 0 };
                (rounds, 0)
            }
            BracketType::Swiss => {
                let rounds = (capacity as f64).log2().ceil() as u32;
                (rounds, 0)
            }
        };

        BracketPreview {
            bracket_type: tournament.bracket_type.to_string(),
            capacity,
            rounds,
            byes,
        }
    }

    /// Fee/payout calculation shared with the server-side create path.
    fn compute_fees(tournament: &Tournament) -> FeePreview {
        let gross_entry_fees = tournament.entry_fee * tournament.max_participants as i64;
        FeePreview {
            entry_fee: tournament.entry_fee,
            entry_fee_currency: tournament.entry_fee_currency.clone(),
            gross_entry_fees,
            prize_pool: tournament.prize_pool,
            prize_pool_currency: tournament.prize_pool_currency.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TournamentType {
    SingleElimination,
    DoubleElimination,
    RoundRobin,
    Swiss,
}

impl std::fmt::Display for TournamentType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TournamentType::SingleElimination => write!(f, "single_elimination"),
            TournamentType::DoubleElimination => write!(f, "double_elimination"),
            TournamentType::RoundRobin => write!(f, "round_robin"),
            TournamentType::Swiss => write!(f, "swiss"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[repr(i32)]
pub enum TournamentStatus {
    Draft = 0,
    Upcoming = 1,
    RegistrationOpen = 2,
    RegistrationClosed = 3,
    InProgress = 4,
    Completed = 5,
    Cancelled = 6,
}

impl std::fmt::Display for TournamentStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TournamentStatus::Draft => write!(f, "draft"),
            TournamentStatus::Upcoming => write!(f, "upcoming"),
            TournamentStatus::RegistrationOpen => write!(f, "registration_open"),
            TournamentStatus::RegistrationClosed => write!(f, "registration_closed"),
            TournamentStatus::InProgress => write!(f, "in_progress"),
            TournamentStatus::Completed => write!(f, "completed"),
            TournamentStatus::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl From<i32> for TournamentStatus {
    fn from(v: i32) -> Self {
        match v {
            0 => TournamentStatus::Draft,
            1 => TournamentStatus::Upcoming,
            2 => TournamentStatus::RegistrationOpen,
            3 => TournamentStatus::RegistrationClosed,
            4 => TournamentStatus::InProgress,
            5 => TournamentStatus::Completed,
            6 => TournamentStatus::Cancelled,
            _ => TournamentStatus::Draft,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TournamentVisibility {
    Public,
    Private,
    InviteOnly,
}

impl std::fmt::Display for TournamentVisibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TournamentVisibility::Public => write!(f, "public"),
            TournamentVisibility::Private => write!(f, "private"),
            TournamentVisibility::InviteOnly => write!(f, "invite_only"),
        }
    }
}

/// Explicit, user-visible rule for resolving local times that are ambiguous
/// (fall-back) or nonexistent (spring-forward) during DST transitions.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum DstResolutionRule {
    /// Ambiguous local times resolve to the earlier instant; nonexistent local
    /// times shift forward by the DST gap.
    Earlier,
    /// Ambiguous local times resolve to the later instant; nonexistent local
    /// times shift forward by the DST gap.
    Later,
}

impl Default for DstResolutionRule {
    fn default() -> Self {
        DstResolutionRule::Earlier
    }
}

impl std::fmt::Display for DstResolutionRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DstResolutionRule::Earlier => write!(f, "earlier"),
            DstResolutionRule::Later => write!(f, "later"),
        }
    }
}

/// Policy governing whether and how a team roster may be changed after the
/// roster lock. Substitutions are always audited and never rewrite rounds that
/// have already been played.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SubstitutionPolicy {
    /// No roster changes are permitted after lock.
    Locked,
    /// Substitutions are allowed only before the first round is played.
    BeforeFirstRound,
    /// Substitutions are allowed at any time, subject to roster size limits.
    Always,
}

impl Default for SubstitutionPolicy {
    fn default() -> Self {
        SubstitutionPolicy::BeforeFirstRound
    }
}

impl std::fmt::Display for SubstitutionPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SubstitutionPolicy::Locked => write!(f, "locked"),
            SubstitutionPolicy::BeforeFirstRound => write!(f, "before_first_round"),
            SubstitutionPolicy::Always => write!(f, "always"),
        }
    }
}

/// Team-level registration request. Captures the eligible roster snapshot,
/// captain, substitutions policy, and rules version at registration time.
#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
pub struct TeamRegistrationRequest {
    pub tournament_id: Uuid,
    /// Captain who owns the registration and is responsible for the roster.
    pub captain_id: Uuid,
    /// Eligible roster snapshot (captain included).
    #[validate(length(min = 1, max = 64))]
    pub roster: Vec<Uuid>,
    #[serde(default)]
    pub substitution_policy: SubstitutionPolicy,
    /// Rules version the team is registering under.
    #[validate(length(min = 1, max = 64))]
    pub rules_version: String,
}

impl TeamRegistrationRequest {
    /// Validate the roster against the tournament's min/max team size and
    /// ensure the captain is part of the roster with no duplicate members.
    pub fn validate_roster(&self, min_team_size: i32, max_team_size: i32) -> Result<(), String> {
        if !self.roster.contains(&self.captain_id) {
            return Err("captain must be part of the roster".to_string());
        }
        let mut seen = std::collections::HashSet::new();
        for member in &self.roster {
            if !seen.insert(*member) {
                return Err(format!("duplicate roster member: {member}"));
            }
        }
        let size = self.roster.len() as i32;
        if size < min_team_size || size > max_team_size {
            return Err(format!(
                "roster size {size} outside allowed range {min_team_size}..={max_team_size}"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
pub struct CreateTournamentRequest {
    #[validate(length(min = 3, max = 255))]
    pub name: String,
    #[validate(length(max = 1000))]
    pub description: Option<String>,
    #[validate(length(min = 1, max = 50))]
    pub game: String,
    pub bracket_type: BracketType,
    pub entry_fee: i64,
    pub entry_fee_currency: String,
    #[validate(range(min = 2, max = 1000))]
    pub max_participants: i32,
    pub start_time: DateTime<Utc>,
    pub registration_deadline: DateTime<Utc>,
    pub rules: Option<String>,
    pub min_skill_level: Option<i32>,
    pub max_skill_level: Option<i32>,
    /// Required IANA timezone identifier (e.g. `America/New_York`).
    pub timezone: String,
    /// Rule applied when the local time is ambiguous or nonexistent.
    #[serde(default)]
    pub dst_resolution: DstResolutionRule,
}

impl CreateTournamentRequest {
    /// Validate the IANA timezone identifier, returning the parsed `Tz`.
    pub fn parse_timezone(&self) -> Result<Tz, String> {
        self.timezone
            .parse::<Tz>()
            .map_err(|_| format!("invalid IANA timezone: {}", self.timezone))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate)]
pub struct UpdateTournamentRequest {
    #[validate(length(min = 3, max = 255))]
    pub name: Option<String>,
    #[validate(length(max = 1000))]
    pub description: Option<String>,
    pub tournament_type: Option<TournamentType>,
    pub entry_fee: Option<Decimal>,
    #[validate(range(min = 2, max = 1000))]
    pub max_participants: Option<i32>,
    pub visibility: Option<TournamentVisibility>,
    pub registration_start: Option<DateTime<Utc>>,
    pub registration_end: Option<DateTime<Utc>>,
    pub start_time: Option<DateTime<Utc>>,
    pub end_time: Option<DateTime<Utc>>,
    pub rules: Option<serde_json::Value>,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentResponse {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub game: String,
    pub max_participants: i32,
    pub current_participants: i32,
    pub entry_fee: i64,
    pub entry_fee_currency: String,
    pub prize_pool: i64,
    pub prize_pool_currency: String,
    pub status: TournamentStatus,
    pub start_time: DateTime<Utc>,
    pub end_time: Option<DateTime<Utc>>,
    pub registration_deadline: DateTime<Utc>,
    pub bracket_type: BracketType,
    pub can_join: bool,
    pub is_participant: bool,
    pub participant_status: Option<ParticipantStatus>,
    /// IANA timezone used for organizer-facing display.
    pub timezone: String,
    /// UTC offset (seconds) captured at scheduling time for display.
    pub display_utc_offset_seconds: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct TournamentParticipant {
    pub id: Uuid,
    pub tournament_id: Uuid,
    pub user_id: Uuid,
    pub registered_at: DateTime<Utc>,
    pub entry_fee_paid: bool,
    pub status: ParticipantStatus,
    pub seed_number: Option<i32>,
    pub current_round: Option<i32>,
    pub eliminated_at: Option<DateTime<Utc>>,
    pub final_rank: Option<i32>,
    pub prize_amount: Option<i64>,
    pub prize_currency: Option<String>,
    pub awarded: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text")]
#[serde(rename_all = "snake_case")]
pub enum ParticipantStatus {
    Registered,
    CheckedIn,
    Active,
    Eliminated,
    Disqualified,
    Withdrawn,
}

impl std::fmt::Display for ParticipantStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParticipantStatus::Registered => write!(f, "registered"),
            ParticipantStatus::CheckedIn => write!(f, "checked_in"),
            ParticipantStatus::Active => write!(f, "active"),
            ParticipantStatus::Eliminated => write!(f, "eliminated"),
            ParticipantStatus::Disqualified => write!(f, "disqualified"),
            ParticipantStatus::Withdrawn => write!(f, "withdrawn"),
        }
    }
}

impl From<String> for ParticipantStatus {
    fn from(s: String) -> Self {
        match s.as_str() {
            "registered" => ParticipantStatus::Registered,
            "checked_in" => ParticipantStatus::CheckedIn,
            "active" => ParticipantStatus::Active,
            "eliminated" => ParticipantStatus::Eliminated,
            "disqualified" => ParticipantStatus::Disqualified,
            "withdrawn" => ParticipantStatus::Withdrawn,
            _ => ParticipantStatus::Registered,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text")]
#[serde(rename_all = "snake_case")]
pub enum BracketType {
    SingleElimination,
    DoubleElimination,
    RoundRobin,
    Swiss,
}

impl std::fmt::Display for BracketType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BracketType::SingleElimination => write!(f, "single_elimination"),
            BracketType::DoubleElimination => write!(f, "double_elimination"),
            BracketType::RoundRobin => write!(f, "round_robin"),
            BracketType::Swiss => write!(f, "swiss"),
        }
    }
}

impl Default for BracketType {
    fn default() -> Self {
        BracketType::SingleElimination
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinTournamentRequest {
    pub payment_method: String,
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrizePool {
    pub total_amount: i64,
    pub currency: String,
    pub distribution: Vec<PrizeDistribution>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrizeDistribution {
    pub rank: i32,
    pub amount: i64,
    pub percentage: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct TournamentMatch {
    pub id: uuid::Uuid,
    pub tournament_id: uuid::Uuid,
    pub round: i32,
    pub position: i32,
    pub player1_id: Option<uuid::Uuid>,
    pub player2_id: Option<uuid::Uuid>,
    pub winner_id: Option<uuid::Uuid>,
    pub status: TournamentMatchStatus,
    pub scheduled_at: Option<chrono::DateTime<chrono::Utc>>,
    pub completed_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text")]
#[serde(rename_all = "snake_case")]
pub enum TournamentMatchStatus {
    Pending,
    InProgress,
    Completed,
    Disputed,
    Cancelled,
}

impl std::fmt::Display for MatchStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TournamentMatchStatus::Pending => write!(f, "pending"),
            TournamentMatchStatus::InProgress => write!(f, "in_progress"),
            TournamentMatchStatus::Completed => write!(f, "completed"),
            TournamentMatchStatus::Disputed => write!(f, "disputed"),
            TournamentMatchStatus::Cancelled => write!(f, "cancelled"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct TournamentRound {
    pub id: uuid::Uuid,
    pub tournament_id: uuid::Uuid,
    pub round_number: i32,
    pub status: RoundStatus,
    pub started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub completed_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text")]
#[serde(rename_all = "snake_case")]
pub enum RoundStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text")]
#[serde(rename_all = "snake_case")]
pub enum RoundType {
    WinnersBracket,
    LosersBracket,
    Finals,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentStanding {
    pub rank: i32,
    pub user_id: uuid::Uuid,
    pub username: String,
    pub wins: i32,
    pub losses: i32,
    pub points: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentListResponse {
    pub tournaments: Vec<Tournament>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

// ─── Organizer change preview ─────────────────────────────────────────────────

/// Proposed edits an organizer wants to preview before applying.
///
/// Only fields present here are diffed; absent fields are treated as unchanged.
/// The endpoint runs the same validation as the create/update path without
/// committing anything.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentChangePreviewRequest {
    /// Proposed new name (None → unchanged).
    pub name: Option<String>,
    /// Proposed new description.
    pub description: Option<String>,
    /// Proposed new rules text.
    pub rules: Option<String>,
    /// Proposed new max_participants (capacity change).
    pub max_participants: Option<i32>,
    /// Proposed new start_time (schedule change).
    pub start_time: Option<chrono::DateTime<chrono::Utc>>,
    /// Proposed new registration_deadline (schedule change).
    pub registration_deadline: Option<chrono::DateTime<chrono::Utc>>,
    /// Proposed new end_time (schedule change).
    pub end_time: Option<chrono::DateTime<chrono::Utc>>,
    /// Proposed new entry_fee.
    pub entry_fee: Option<i64>,
    /// Proposed new prize_pool.
    pub prize_pool: Option<i64>,
}

/// A single field diff entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FieldDiff {
    /// Human-readable field name shown to the organizer.
    pub field: String,
    /// Machine-readable category: `"schedule"`, `"rules"`, `"capacity"`, `"fees"`.
    pub category: String,
    /// Published value as a display string.
    pub before: String,
    /// Proposed value as a display string.
    pub after: String,
}

/// Result of the organizer preview endpoint.
///
/// Callers should block applying the change when
/// `requires_confirmation` is `true` until the organizer has explicitly
/// acknowledged that registered players will be affected.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentChangePreview {
    /// Tournament id the diff applies to.
    pub tournament_id: uuid::Uuid,
    /// True if the proposed configuration passes create-path validation.
    pub valid: bool,
    /// Validation errors (empty when `valid`).
    pub validation_errors: Vec<String>,
    /// Per-field before/after diff (only changed fields).
    pub diff: Vec<FieldDiff>,
    /// How many registered (non-withdrawn/non-disqualified) participants exist.
    pub registered_player_count: i64,
    /// True when at least one of the changed fields (schedule, rules, capacity,
    /// or fees) affects existing registered players — the organizer must
    /// explicitly confirm before the edit is applied.
    pub requires_confirmation: bool,
    /// Categories that changed and affect registered players.
    pub affected_categories: Vec<String>,
    /// Stable content hash of the published rules snapshot before the edit.
    pub published_snapshot_hash: String,
    /// Rules snapshot the proposed config would produce (None when invalid).
    pub proposed_snapshot: Option<TournamentRulesSnapshot>,
}

#[cfg(test)]
mod tournament_change_preview_tests {
    use super::*;
    use chrono::TimeZone;

    fn base_tournament() -> Tournament {
        Tournament {
            id: Uuid::new_v4(),
            name: "Weekly Cup".to_string(),
            description: Some("A weekly tournament".to_string()),
            game: "chess".to_string(),
            max_participants: 16,
            entry_fee: 1000,
            entry_fee_currency: "USD".to_string(),
            prize_pool: 10000,
            prize_pool_currency: "USD".to_string(),
            status: TournamentStatus::RegistrationOpen,
            start_time: Utc.with_ymd_and_hms(2030, 6, 1, 18, 0, 0).unwrap(),
            end_time: Some(Utc.with_ymd_and_hms(2030, 6, 2, 18, 0, 0).unwrap()),
            registration_deadline: Utc.with_ymd_and_hms(2030, 5, 31, 18, 0, 0).unwrap(),
            created_by: Some(Uuid::new_v4()),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            bracket_type: BracketType::SingleElimination,
            rules: Some("No cheating".to_string()),
            min_skill_level: None,
            max_skill_level: None,
            cleaned_up_at: None,
            timezone: "UTC".to_string(),
            display_utc_offset_seconds: 0,
        }
    }

    // ── TournamentConfigPreview ───────────────────────────────────────────────

    #[test]
    fn valid_config_produces_valid_preview() {
        let t = base_tournament();
        let preview = TournamentConfigPreview::preview(&t);
        assert!(preview.valid, "expected valid, errors: {:?}", preview.errors);
        assert!(preview.errors.is_empty());
        assert!(preview.bracket.is_some());
        assert!(preview.fees.is_some());
        assert!(preview.rules_snapshot.is_some());
    }

    #[test]
    fn empty_name_is_invalid() {
        let mut t = base_tournament();
        t.name = "".to_string();
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("name")));
    }

    #[test]
    fn empty_game_is_invalid() {
        let mut t = base_tournament();
        t.game = "   ".to_string();
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("game")));
    }

    #[test]
    fn max_participants_less_than_two_is_invalid() {
        let mut t = base_tournament();
        t.max_participants = 1;
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("max_participants")));
    }

    #[test]
    fn negative_entry_fee_is_invalid() {
        let mut t = base_tournament();
        t.entry_fee = -1;
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("entry_fee")));
    }

    #[test]
    fn registration_deadline_after_start_is_invalid() {
        let mut t = base_tournament();
        t.registration_deadline = t.start_time + chrono::Duration::hours(1);
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("registration_deadline")));
    }

    #[test]
    fn end_time_before_start_is_invalid() {
        let mut t = base_tournament();
        t.end_time = Some(t.start_time - chrono::Duration::hours(1));
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("end_time")));
    }

    #[test]
    fn invalid_skill_range_is_invalid() {
        let mut t = base_tournament();
        t.min_skill_level = Some(100);
        t.max_skill_level = Some(50);
        let preview = TournamentConfigPreview::preview(&t);
        assert!(!preview.valid);
        assert!(preview.errors.iter().any(|e| e.contains("skill_level")));
    }

    #[test]
    fn invalid_config_produces_no_bracket_or_fees() {
        let mut t = base_tournament();
        t.name = String::new();
        let preview = TournamentConfigPreview::preview(&t);
        assert!(preview.bracket.is_none());
        assert!(preview.fees.is_none());
        assert!(preview.rules_snapshot.is_none());
    }

    #[test]
    fn single_elimination_bracket_rounds_are_correct() {
        let mut t = base_tournament();
        t.max_participants = 16;
        t.bracket_type = BracketType::SingleElimination;
        let preview = TournamentConfigPreview::preview(&t);
        let b = preview.bracket.unwrap();
        assert_eq!(b.rounds, 4); // log2(16) = 4
        assert_eq!(b.byes, 0);
    }

    #[test]
    fn single_elimination_with_non_power_of_two_has_byes() {
        let mut t = base_tournament();
        t.max_participants = 10;
        t.bracket_type = BracketType::SingleElimination;
        let preview = TournamentConfigPreview::preview(&t);
        let b = preview.bracket.unwrap();
        // next_power_of_two(10) = 16; byes = 16 - 10 = 6
        assert_eq!(b.byes, 6);
        assert_eq!(b.rounds, 4);
    }

    #[test]
    fn round_robin_rounds_equal_participants_minus_one() {
        let mut t = base_tournament();
        t.max_participants = 8;
        t.bracket_type = BracketType::RoundRobin;
        let preview = TournamentConfigPreview::preview(&t);
        let b = preview.bracket.unwrap();
        assert_eq!(b.rounds, 7);
        assert_eq!(b.byes, 0);
    }

    #[test]
    fn fees_gross_entry_fees_is_capacity_times_entry_fee() {
        let mut t = base_tournament();
        t.max_participants = 8;
        t.entry_fee = 500;
        let preview = TournamentConfigPreview::preview(&t);
        let f = preview.fees.unwrap();
        assert_eq!(f.gross_entry_fees, 4000);
    }

    // ── TournamentRulesSnapshot ───────────────────────────────────────────────

    #[test]
    fn snapshot_hash_is_stable_for_same_config() {
        let t = base_tournament();
        let s1 = TournamentRulesSnapshot::capture(&t);
        let s2 = TournamentRulesSnapshot::capture(&t);
        assert_eq!(s1.hash, s2.hash);
    }

    #[test]
    fn snapshot_hash_changes_when_rules_change() {
        let t1 = base_tournament();
        let mut t2 = base_tournament();
        t2.rules = Some("New rules".to_string());
        let s1 = TournamentRulesSnapshot::capture(&t1);
        let s2 = TournamentRulesSnapshot::capture(&t2);
        assert_ne!(s1.hash, s2.hash);
    }

    #[test]
    fn snapshot_hash_changes_when_capacity_changes() {
        let t1 = base_tournament();
        let mut t2 = base_tournament();
        t2.max_participants = 32;
        let s1 = TournamentRulesSnapshot::capture(&t1);
        let s2 = TournamentRulesSnapshot::capture(&t2);
        assert_ne!(s1.hash, s2.hash);
    }

    #[test]
    fn snapshot_hash_changes_when_schedule_changes() {
        let t1 = base_tournament();
        let mut t2 = base_tournament();
        t2.start_time = Utc.with_ymd_and_hms(2030, 7, 1, 18, 0, 0).unwrap();
        let s1 = TournamentRulesSnapshot::capture(&t1);
        let s2 = TournamentRulesSnapshot::capture(&t2);
        assert_ne!(s1.hash, s2.hash);
    }

    #[test]
    fn snapshot_verify_passes_for_unmodified_snapshot() {
        let t = base_tournament();
        let s = TournamentRulesSnapshot::capture(&t);
        assert!(s.verify());
    }

    #[test]
    fn snapshot_verify_fails_after_hash_tampered() {
        let t = base_tournament();
        let mut s = TournamentRulesSnapshot::capture(&t);
        s.hash = "tampered_hash".to_string();
        assert!(!s.verify());
    }

    #[test]
    fn snapshot_differs_from_detects_changed_config() {
        let t1 = base_tournament();
        let mut t2 = base_tournament();
        t2.rules = Some("Updated rules".to_string());
        let s = TournamentRulesSnapshot::capture(&t1);
        assert!(s.differs_from(&t2));
    }

    #[test]
    fn snapshot_differs_from_returns_false_for_same_config() {
        let t = base_tournament();
        let s = TournamentRulesSnapshot::capture(&t);
        assert!(!s.differs_from(&t));
    }

    // ── FieldDiff equality ────────────────────────────────────────────────────

    #[test]
    fn field_diff_equality() {
        let d1 = FieldDiff {
            field: "rules".to_string(),
            category: "rules".to_string(),
            before: "old".to_string(),
            after: "new".to_string(),
        };
        let d2 = d1.clone();
        assert_eq!(d1, d2);
    }

    #[test]
    fn field_diff_inequality_on_different_values() {
        let d1 = FieldDiff {
            field: "rules".to_string(),
            category: "rules".to_string(),
            before: "old".to_string(),
            after: "new".to_string(),
        };
        let d2 = FieldDiff {
            field: "rules".to_string(),
            category: "rules".to_string(),
            before: "old".to_string(),
            after: "other".to_string(),
        };
        assert_ne!(d1, d2);
    }
}
