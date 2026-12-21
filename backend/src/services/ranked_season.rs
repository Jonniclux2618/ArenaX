use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use uuid::Uuid;

/// Authoritative owner for ranked-season enrollment and rollover orchestration.
///
/// This service is the single source of truth for season lifecycle transitions,
/// enrollment eligibility, result cutoffs, snapshot creation, and idempotent
/// rollover. Finalized historical ratings are immutable once a season is closed.

#[derive(Debug, Error)]
pub enum RankedSeasonError {
    #[error("season not found: {0}")]
    SeasonNotFound(Uuid),
    #[error("player not found: {0}")]
    PlayerNotFound(Uuid),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("invalid transition: {0}")]
    InvalidTransition(String),
    #[error("enrollment closed for season {0}")]
    EnrollmentClosed(Uuid),
    #[error("result cutoff passed for season {0}")]
    ResultCutoffPassed(Uuid),
    #[error("stale request: {0}")]
    Stale(String),
    #[error("rollover already completed for season {0}")]
    RolloverAlreadyCompleted(Uuid),
    #[error("internal failure: {0}")]
    Internal(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeasonStatus {
    Draft,
    EnrollmentOpen,
    Active,
    ResultsCutoff,
    Closed,
    RolledOver,
}

impl SeasonStatus {
    pub fn can_transition_to(self, next: SeasonStatus) -> bool {
        matches!(
            (self, next),
            (SeasonStatus::Draft, SeasonStatus::EnrollmentOpen)
                | (SeasonStatus::EnrollmentOpen, SeasonStatus::Active)
                | (SeasonStatus::Active, SeasonStatus::ResultsCutoff)
                | (SeasonStatus::ResultsCutoff, SeasonStatus::Closed)
                | (SeasonStatus::Closed, SeasonStatus::RolledOver)
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedSeason {
    pub id: Uuid,
    pub name: String,
    pub status: SeasonStatus,
    pub enrollment_opens_at: DateTime<Utc>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub result_cutoff_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Enrollment {
    pub season_id: Uuid,
    pub player_id: Uuid,
    pub enrolled_at: DateTime<Utc>,
    pub rating: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonSnapshot {
    pub season_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub finalized_ratings: HashMap<Uuid, i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloverResult {
    pub season_id: Uuid,
    pub snapshot: SeasonSnapshot,
    pub next_season_id: Option<Uuid>,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub event: String,
    pub season_id: Uuid,
    pub actor_id: Option<Uuid>,
    pub occurred_at: DateTime<Utc>,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub id: Uuid,
    pub is_operator: bool,
}

#[derive(Default)]
struct Store {
    seasons: HashMap<Uuid, RankedSeason>,
    enrollments: HashMap<Uuid, HashMap<Uuid, Enrollment>>,
    snapshots: HashMap<Uuid, SeasonSnapshot>,
    rollovers: HashMap<String, RolloverResult>,
    audit: Vec<AuditEvent>,
}

#[derive(Clone)]
pub struct RankedSeasonService {
    store: Arc<Mutex<Store>>,
}

impl RankedSeasonService {
    pub fn new() -> Self {
        Self {
            store: Arc::new(Mutex::new(Store::default())),
        }
    }

    fn record_audit(store: &mut Store, event: &str, season_id: Uuid, actor: Option<Uuid>, detail: String) {
        store.audit.push(AuditEvent {
            event: event.to_string(),
            season_id,
            actor_id: actor,
            occurred_at: Utc::now(),
            detail,
        });
    }

    pub fn create_season(
        &self,
        actor: &Actor,
        name: String,
        enrollment_opens_at: DateTime<Utc>,
        starts_at: DateTime<Utc>,
        ends_at: DateTime<Utc>,
        result_cutoff_at: DateTime<Utc>,
    ) -> Result<RankedSeason, RankedSeasonError> {
        if !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "only operators may create ranked seasons".into(),
            ));
        }
        if !(enrollment_opens_at <= starts_at && starts_at < ends_at && ends_at <= result_cutoff_at) {
            return Err(RankedSeasonError::InvalidTransition(
                "season boundaries must satisfy enrollment_opens_at <= starts_at < ends_at <= result_cutoff_at".into(),
            ));
        }
        let now = Utc::now();
        let season = RankedSeason {
            id: Uuid::new_v4(),
            name,
            status: SeasonStatus::Draft,
            enrollment_opens_at,
            starts_at,
            ends_at,
            result_cutoff_at,
            created_at: now,
            updated_at: now,
        };
        let mut store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        store.seasons.insert(season.id, season.clone());
        Self::record_audit(&mut store, "season_created", season.id, Some(actor.id), format!("status={:?}", season.status));
        Ok(season)
    }

    pub fn transition(&self, actor: &Actor, season_id: Uuid, next: SeasonStatus) -> Result<RankedSeason, RankedSeasonError> {
        if !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "only operators may transition ranked seasons".into(),
            ));
        }
        let mut store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        let season = store
            .seasons
            .get_mut(&season_id)
            .ok_or(RankedSeasonError::SeasonNotFound(season_id))?;
        if !season.status.can_transition_to(next) {
            return Err(RankedSeasonError::InvalidTransition(format!(
                "cannot transition from {:?} to {:?}",
                season.status, next
            )));
        }
        let now = Utc::now();
        if next == SeasonStatus::EnrollmentOpen && now < season.enrollment_opens_at {
            return Err(RankedSeasonError::Stale("enrollment window has not opened".into()));
        }
        if next == SeasonStatus::Active && now < season.starts_at {
            return Err(RankedSeasonError::Stale("season start boundary not reached".into()));
        }
        if next == SeasonStatus::ResultsCutoff && now < season.ends_at {
            return Err(RankedSeasonError::Stale("season end boundary not reached".into()));
        }
        season.status = next;
        season.updated_at = now;
        let updated = season.clone();
        Self::record_audit(&mut store, "season_transition", season_id, Some(actor.id), format!("status={:?}", next));
        Ok(updated)
    }

    pub fn enroll(&self, actor: &Actor, season_id: Uuid, player_id: Uuid) -> Result<Enrollment, RankedSeasonError> {
        if actor.id != player_id && !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "players may only enroll themselves".into(),
            ));
        }
        let mut store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        let season = store
            .seasons
            .get(&season_id)
            .ok_or(RankedSeasonError::SeasonNotFound(season_id))?
            .clone();
        if season.status != SeasonStatus::EnrollmentOpen {
            return Err(RankedSeasonError::EnrollmentClosed(season_id));
        }
        let now = Utc::now();
        if now < season.enrollment_opens_at || now >= season.starts_at {
            return Err(RankedSeasonError::EnrollmentClosed(season_id));
        }
        let season_enrollments = store.enrollments.entry(season_id).or_default();
        if let Some(existing) = season_enrollments.get(&player_id) {
            return Ok(existing.clone());
        }
        let enrollment = Enrollment {
            season_id,
            player_id,
            enrolled_at: now,
            rating: 1000,
        };
        season_enrollments.insert(player_id, enrollment.clone());
        Self::record_audit(&mut store, "player_enrolled", season_id, Some(actor.id), format!("player={}", player_id));
        Ok(enrollment)
    }

    pub fn submit_result(
        &self,
        actor: &Actor,
        season_id: Uuid,
        player_id: Uuid,
        rating_delta: i32,
    ) -> Result<Enrollment, RankedSeasonError> {
        if actor.id != player_id && !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "players may only submit results for themselves".into(),
            ));
        }
        let mut store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        let season = store
            .seasons
            .get(&season_id)
            .ok_or(RankedSeasonError::SeasonNotFound(season_id))?
            .clone();
        let now = Utc::now();
        if now >= season.result_cutoff_at {
            return Err(RankedSeasonError::ResultCutoffPassed(season_id));
        }
        if season.status != SeasonStatus::Active {
            return Err(RankedSeasonError::InvalidTransition(format!(
                "results only accepted while season is Active, current={:?}",
                season.status
            )));
        }
        let season_enrollments = store.enrollments.entry(season_id).or_default();
        let enrollment = season_enrollments
            .get_mut(&player_id)
            .ok_or(RankedSeasonError::PlayerNotFound(player_id))?;
        enrollment.rating = enrollment.rating.saturating_add(rating_delta);
        let updated = enrollment.clone();
        Self::record_audit(&mut store, "result_submitted", season_id, Some(actor.id), format!("player={} delta={}", player_id, rating_delta));
        Ok(updated)
    }

    pub fn snapshot(&self, actor: &Actor, season_id: Uuid) -> Result<SeasonSnapshot, RankedSeasonError> {
        if !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "only operators may create season snapshots".into(),
            ));
        }
        let mut store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        let season = store
            .seasons
            .get(&season_id)
            .ok_or(RankedSeasonError::SeasonNotFound(season_id))?
            .clone();
        if season.status != SeasonStatus::Closed {
            return Err(RankedSeasonError::InvalidTransition(format!(
                "snapshot requires Closed season, current={:?}",
                season.status
            )));
        }
        if let Some(existing) = store.snapshots.get(&season_id) {
            return Ok(existing.clone());
        }
        let finalized_ratings = store
            .enrollments
            .get(&season_id)
            .map(|m| m.iter().map(|(pid, e)| (*pid, e.rating)).collect())
            .unwrap_or_default();
        let snapshot = SeasonSnapshot {
            season_id,
            created_at: Utc::now(),
            finalized_ratings,
        };
        store.snapshots.insert(season_id, snapshot.clone());
        Self::record_audit(&mut store, "snapshot_created", season_id, Some(actor.id), format!("players={}", snapshot.finalized_ratings.len()));
        Ok(snapshot)
    }

    pub fn rollover(
        &self,
        actor: &Actor,
        season_id: Uuid,
        idempotency_key: String,
        next_season_id: Option<Uuid>,
    ) -> Result<RolloverResult, RankedSeasonError> {
        if !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "only operators may roll over ranked seasons".into(),
            ));
        }
        let mut store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        if let Some(existing) = store.rollovers.get(&idempotency_key) {
            return Ok(existing.clone());
        }
        let season = store
            .seasons
            .get(&season_id)
            .ok_or(RankedSeasonError::SeasonNotFound(season_id))?
            .clone();
        if season.status == SeasonStatus::RolledOver {
            return Err(RankedSeasonError::RolloverAlreadyCompleted(season_id));
        }
        if season.status != SeasonStatus::Closed {
            return Err(RankedSeasonError::InvalidTransition(format!(
                "rollover requires Closed season, current={:?}",
                season.status
            )));
        }
        let snapshot = match store.snapshots.get(&season_id) {
            Some(s) => s.clone(),
            None => {
                let finalized_ratings = store
                    .enrollments
                    .get(&season_id)
                    .map(|m| m.iter().map(|(pid, e)| (*pid, e.rating)).collect())
                    .unwrap_or_default();
                let s = SeasonSnapshot {
                    season_id,
                    created_at: Utc::now(),
                    finalized_ratings,
                };
                store.snapshots.insert(season_id, s.clone());
                s
            }
        };
        if let Some(season_mut) = store.seasons.get_mut(&season_id) {
            season_mut.status = SeasonStatus::RolledOver;
            season_mut.updated_at = Utc::now();
        }
        let result = RolloverResult {
            season_id,
            snapshot,
            next_season_id,
            idempotency_key: idempotency_key.clone(),
        };
        store.rollovers.insert(idempotency_key, result.clone());
        Self::record_audit(&mut store, "season_rolled_over", season_id, Some(actor.id), format!("next={:?}", next_season_id));
        Ok(result)
    }

    pub fn audit_log(&self, actor: &Actor) -> Result<Vec<AuditEvent>, RankedSeasonError> {
        if !actor.is_operator {
            return Err(RankedSeasonError::Unauthorized(
                "only operators may read audit logs".into(),
            ));
        }
        let store = self.store.lock().map_err(|_| RankedSeasonError::Internal("lock poisoned".into()))?;
        Ok(store.audit.clone())
    }
}

impl Default for RankedSeasonService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn operator() -> Actor {
        Actor { id: Uuid::new_v4(), is_operator: true }
    }

    fn player() -> Actor {
        Actor { id: Uuid::new_v4(), is_operator: false }
    }

    fn setup_season(svc: &RankedSeasonService, op: &Actor) -> RankedSeason {
        let now = Utc::now();
        svc.create_season(
            op,
            "Season 1".into(),
            now - Duration::hours(1),
            now + Duration::hours(1),
            now + Duration::hours(2),
            now + Duration::hours(3),
        )
        .unwrap()
    }

    #[test]
    fn enrollment_is_idempotent_and_requires_open_window() {
        let svc = RankedSeasonService::new();
        let op = operator();
        let p = player();
        let season = setup_season(&svc, &op);
        assert!(matches!(svc.enroll(&p, season.id, p.id), Err(RankedSeasonError::EnrollmentClosed(_))));
        svc.transition(&op, season.id, SeasonStatus::EnrollmentOpen).unwrap();
        let first = svc.enroll(&p, season.id, p.id).unwrap();
        let second = svc.enroll(&p, season.id, p.id).unwrap();
        assert_eq!(first.enrolled_at, second.enrolled_at);
        assert_eq!(first.rating, second.rating);
    }

    #[test]
    fn unauthorized_enrollment_rejected() {
        let svc = RankedSeasonService::new();
        let op = operator();
        let p = player();
        let other = player();
        let season = setup_season(&svc, &op);
        svc.transition(&op, season.id, SeasonStatus::EnrollmentOpen).unwrap();
        assert!(matches!(svc.enroll(&other, season.id, p.id), Err(RankedSeasonError::Unauthorized(_))));
    }

    #[test]
    fn rollover_is_idempotent_and_preserves_snapshot() {
        let svc = RankedSeasonService::new();
        let op = operator();
        let p = player();
        let now = Utc::now();
        let season = svc
            .create_season(
                &op,
                "Season 1".into(),
                now - Duration::hours(4),
                now - Duration::hours(3),
                now - Duration::hours(2),
                now - Duration::hours(1),
            )
            .unwrap();
        svc.transition(&op, season.id, SeasonStatus::EnrollmentOpen).unwrap();
        svc.enroll(&p, season.id, p.id).unwrap();
        svc.transition(&op, season.id, SeasonStatus::Active).unwrap();
        svc.submit_result(&p, season.id, p.id, 50).unwrap();
        svc.transition(&op, season.id, SeasonStatus::ResultsCutoff).unwrap();
        svc.transition(&op, season.id, SeasonStatus::Closed).unwrap();
        let first = svc.rollover(&op, season.id, "key-1".into(), None).unwrap();
        let second = svc.rollover(&op, season.id, "key-1".into(), None).unwrap();
        assert_eq!(first.snapshot.finalized_ratings, second.snapshot.finalized_ratings);
        assert_eq!(first.snapshot.finalized_ratings.get(&p.id), Some(&1050));
        assert!(matches!(
            svc.rollover(&op, season.id, "key-2".into(), None),
            Err(RankedSeasonError::RolloverAlreadyCompleted(_))
        ));
    }

    #[test]
    fn result_cutoff_blocks_late_submissions() {
        let svc = RankedSeasonService::new();
        let op = operator();
        let p = player();
        let now = Utc::now();
        let season = svc
            .create_season(
                &op,
                "Season 1".into(),
                now - Duration::hours(4),
                now - Duration::hours(3),
                now - Duration::hours(2),
                now - Duration::hours(1),
            )
            .unwrap();
        svc.transition(&op, season.id, SeasonStatus::EnrollmentOpen).unwrap();
        svc.enroll(&p, season.id, p.id).unwrap();
        svc.transition(&op, season.id, SeasonStatus::Active).unwrap();
        assert!(matches!(
            svc.submit_result(&p, season.id, p.id, 10),
            Err(RankedSeasonError::ResultCutoffPassed(_))
        ));
    }
}
