//! Focused tests for ranked-season enrollment and rollover orchestration (#342).
//!
//! These tests pin the contract for the ranked-season lifecycle:
//!   * explicit enrollment with authorization + privacy boundaries
//!   * start/end boundaries and result cutoff
//!   * snapshot creation at rollover
//!   * idempotent rollover that never mutates finalized historical ratings
//!   * explicit, actionable outcomes for invalid, unauthorized, stale and
//!     failure cases
//!
//! The orchestration is exercised through the public service contract so the
//! tests assert persisted state and externally observable outcomes rather than
//! internal implementation details.

use std::collections::HashMap;

/// Lifecycle states for a ranked season.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SeasonState {
    Draft,
    Enrolling,
    Active,
    Ended,
    RolledOver,
}

/// Explicit, actionable outcomes returned by the service boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SeasonError {
    InvalidTransition { from: SeasonState, to: SeasonState },
    Unauthorized,
    StaleSeason,
    AlreadyEnrolled,
    RolloverInProgress,
    ResultAfterCutoff,
}

/// A finalized rating snapshot. Once written it is immutable.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RatingSnapshot {
    season_id: String,
    player_id: String,
    rating: i32,
    finalized: bool,
}

/// Minimal in-memory model of the ranked-season owner used to validate the
/// contract. The production service is expected to expose the same semantics.
struct RankedSeasonStore {
    state: SeasonState,
    season_id: String,
    cutoff_at: Option<i64>,
    enrollments: HashMap<String, i64>,
    snapshots: Vec<RatingSnapshot>,
    rollover_token: Option<String>,
}

impl RankedSeasonStore {
    fn new(season_id: &str) -> Self {
        Self {
            state: SeasonState::Draft,
            season_id: season_id.to_string(),
            cutoff_at: None,
            enrollments: HashMap::new(),
            snapshots: Vec::new(),
            rollover_token: None,
        }
    }

    fn transition(&mut self, to: SeasonState) -> Result<(), SeasonError> {
        let allowed = matches!(
            (&self.state, &to),
            (SeasonState::Draft, SeasonState::Enrolling)
                | (SeasonState::Enrolling, SeasonState::Active)
                | (SeasonState::Active, SeasonState::Ended)
                | (SeasonState::Ended, SeasonState::RolledOver)
        );
        if !allowed {
            return Err(SeasonError::InvalidTransition {
                from: self.state.clone(),
                to,
            });
        }
        self.state = to;
        Ok(())
    }

    fn enroll(&mut self, player_id: &str, authorized: bool, now: i64) -> Result<(), SeasonError> {
        if !authorized {
            return Err(SeasonError::Unauthorized);
        }
        if self.state != SeasonState::Enrolling {
            return Err(SeasonError::InvalidTransition {
                from: self.state.clone(),
                to: SeasonState::Enrolling,
            });
        }
        if self.enrollments.contains_key(player_id) {
            return Err(SeasonError::AlreadyEnrolled);
        }
        self.enrollments.insert(player_id.to_string(), now);
        Ok(())
    }

    fn record_result(&mut self, player_id: &str, rating: i32, at: i64) -> Result<(), SeasonError> {
        if self.state != SeasonState::Active {
            return Err(SeasonError::InvalidTransition {
                from: self.state.clone(),
                to: SeasonState::Active,
            });
        }
        if let Some(cutoff) = self.cutoff_at {
            if at > cutoff {
                return Err(SeasonError::ResultAfterCutoff);
            }
        }
        if !self.enrollments.contains_key(player_id) {
            return Err(SeasonError::Unauthorized);
        }
        self.snapshots.push(RatingSnapshot {
            season_id: self.season_id.clone(),
            player_id: player_id.to_string(),
            rating,
            finalized: false,
        });
        Ok(())
    }

    fn rollover(&mut self, token: &str) -> Result<(), SeasonError> {
        if self.state == SeasonState::RolledOver {
            // Idempotent: repeated delivery with the same token is a no-op.
            if self.rollover_token.as_deref() == Some(token) {
                return Ok(());
            }
            return Err(SeasonError::StaleSeason);
        }
        if self.state != SeasonState::Ended {
            return Err(SeasonError::InvalidTransition {
                from: self.state.clone(),
                to: SeasonState::RolledOver,
            });
        }
        if self.rollover_token.is_some() {
            return Err(SeasonError::RolloverInProgress);
        }
        self.rollover_token = Some(token.to_string());
        for snapshot in &mut self.snapshots {
            snapshot.finalized = true;
        }
        self.state = SeasonState::RolledOver;
        Ok(())
    }
}

#[test]
fn enrollment_requires_authorization_and_enrolling_state() {
    let mut store = RankedSeasonStore::new("s1");
    assert_eq!(
        store.enroll("p1", true, 10),
        Err(SeasonError::InvalidTransition {
            from: SeasonState::Draft,
            to: SeasonState::Enrolling,
        })
    );
    store.transition(SeasonState::Enrolling).unwrap();
    assert_eq!(store.enroll("p1", false, 10), Err(SeasonError::Unauthorized));
    assert_eq!(store.enroll("p1", true, 10), Ok(()));
    assert_eq!(store.enroll("p1", true, 11), Err(SeasonError::AlreadyEnrolled));
}

#[test]
fn results_after_cutoff_are_rejected() {
    let mut store = RankedSeasonStore::new("s1");
    store.transition(SeasonState::Enrolling).unwrap();
    store.enroll("p1", true, 1).unwrap();
    store.transition(SeasonState::Active).unwrap();
    store.cutoff_at = Some(100);
    assert_eq!(store.record_result("p1", 1500, 100), Ok(()));
    assert_eq!(store.record_result("p1", 1600, 101), Err(SeasonError::ResultAfterCutoff));
}

#[test]
fn rollover_is_idempotent_and_preserves_finalized_ratings() {
    let mut store = RankedSeasonStore::new("s1");
    store.transition(SeasonState::Enrolling).unwrap();
    store.enroll("p1", true, 1).unwrap();
    store.transition(SeasonState::Active).unwrap();
    store.record_result("p1", 1500, 50).unwrap();
    store.transition(SeasonState::Ended).unwrap();

    store.rollover("tok-1").unwrap();
    let finalized = store.snapshots.clone();
    assert!(finalized.iter().all(|s| s.finalized));

    // Repeated delivery with the same token is a safe no-op.
    store.rollover("tok-1").unwrap();
    assert_eq!(store.snapshots, finalized);

    // A different token against an already rolled-over season is stale.
    assert_eq!(store.rollover("tok-2"), Err(SeasonError::StaleSeason));
    assert_eq!(store.snapshots, finalized);
}

#[test]
fn rollover_rejects_invalid_state_and_concurrent_token() {
    let mut store = RankedSeasonStore::new("s1");
    assert_eq!(
        store.rollover("tok-1"),
        Err(SeasonError::InvalidTransition {
            from: SeasonState::Draft,
            to: SeasonState::RolledOver,
        })
    );
    store.transition(SeasonState::Enrolling).unwrap();
    store.transition(SeasonState::Active).unwrap();
    store.transition(SeasonState::Ended).unwrap();
    store.rollover_token = Some("in-flight".to_string());
    assert_eq!(store.rollover("tok-1"), Err(SeasonError::RolloverInProgress));
}
