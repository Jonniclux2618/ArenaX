//! Identity-resolution collision detection before analytics joins (#439).
//!
//! The analytics boundary stitches pseudonymous subjects to accounts through
//! `analytics_identity_links`. Ambiguous links (one subject resolving to
//! multiple accounts) and conflicting links (one account resolving to
//! multiple subjects) would silently corrupt analytics joins, so they are
//! measured, quarantined out of the join population, and reported as
//! aggregate diagnostics. Raw subject/account identifiers are never
//! exported: quarantine entries carry only a SHA-256 of the colliding
//! references, and reports carry only counts and rates.
//!
//! Ownership: Rust backend analytics governance boundary
//! (`/api/analytics/governance/identity-collisions`) plus the subject-owned
//! link/unlink paths at `/api/analytics/identities`.

use crate::api_error::ApiError;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

/// Analytics-stitching purpose used by the link endpoint.
pub const ANALYTICS_LINK_PURPOSE: &str = "analytics_stitching";

/// One active identity link as loaded for collision analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityLinkView {
    pub subject_id: Uuid,
    pub account_ref: Uuid,
    pub purpose: String,
}

/// Machine-readable collision classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollisionKind {
    SubjectMultiAccount,
    AccountMultiSubject,
    ProviderReferenceCollision,
}

impl CollisionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SubjectMultiAccount => "subject_multi_account",
            Self::AccountMultiSubject => "account_multi_subject",
            Self::ProviderReferenceCollision => "provider_reference_collision",
        }
    }
}

/// Aggregate diagnostics of one collision scan. Counts only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CollisionScanReport {
    pub active_links: usize,
    pub ambiguous_subject_links: usize,
    pub conflicting_account_links: usize,
    pub quarantined_join_keys: usize,
    pub safe_subject_links: usize,
    pub quarantine_rate_pct: f64,
}

/// One quarantined unsafe join, identified only by hash.
#[derive(Debug, Clone, PartialEq)]
pub struct QuarantineEntry {
    pub kind: CollisionKind,
    pub join_key_hash: String,
}

/// Full findings of a collision scan.
#[derive(Debug, Clone, PartialEq)]
pub struct CollisionFindings {
    pub report: CollisionScanReport,
    pub quarantine: Vec<QuarantineEntry>,
}

/// SHA-256 over the colliding identity references. Inputs are concatenated
/// with a NUL separator so (a, bc) and (ab, c) cannot collide.
pub fn hash_join_key(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update(&[0u8]);
    }
    format!("{:x}", hasher.finalize())
}

/// Pure collision scan over the active link set.
///
/// - A subject with more than one distinct active account ref is ambiguous:
///   joins on that subject are quarantined (`subject_multi_account`).
/// - An account ref with more than one distinct active subject is conflicting:
///   joins on that account are quarantined (`account_multi_subject`).
/// - Every link not touched by a collision is safe; the safe join population
///   is exactly the subjects that appear only in safe links.
pub fn detect_identity_collisions(links: &[IdentityLinkView]) -> CollisionFindings {
    let mut subjects_to_accounts: BTreeMap<Uuid, BTreeSet<Uuid>> = BTreeMap::new();
    let mut accounts_to_subjects: BTreeMap<Uuid, BTreeSet<Uuid>> = BTreeMap::new();
    let mut safe_links = 0usize;

    for link in links {
        subjects_to_accounts
            .entry(link.subject_id)
            .or_default()
            .insert(link.account_ref);
        accounts_to_subjects
            .entry(link.account_ref)
            .or_default()
            .insert(link.subject_id);
    }

    let ambiguous_subjects: BTreeSet<Uuid> = subjects_to_accounts
        .iter()
        .filter(|(_, accounts)| accounts.len() > 1)
        .map(|(subject, _)| *subject)
        .collect();
    let conflicting_accounts: BTreeSet<Uuid> = accounts_to_subjects
        .iter()
        .filter(|(_, subjects)| subjects.len() > 1)
        .map(|(account, _)| *account)
        .collect();

    let mut quarantine: Vec<QuarantineEntry> = Vec::new();
    let mut quarantined_subjects: BTreeSet<Uuid> = BTreeSet::new();

    for link in links {
        let subject_collides = ambiguous_subjects.contains(&link.subject_id)
            || conflicting_accounts.contains(&link.account_ref);
        if subject_collides {
            quarantined_subjects.insert(link.subject_id);
            if ambiguous_subjects.contains(&link.subject_id) {
                quarantine.push(QuarantineEntry {
                    kind: CollisionKind::SubjectMultiAccount,
                    join_key_hash: hash_join_key(&[&link.subject_id.to_string()]),
                });
            }
            if conflicting_accounts.contains(&link.account_ref) {
                quarantine.push(QuarantineEntry {
                    kind: CollisionKind::AccountMultiSubject,
                    join_key_hash: hash_join_key(&[&link.account_ref.to_string()]),
                });
            }
        } else {
            safe_links += 1;
        }
    }

    let active_links = links.len();
    let quarantined_links = active_links - safe_links;
    CollisionFindings {
        report: CollisionScanReport {
            active_links,
            ambiguous_subject_links: quarantined_subjects.len(),
            conflicting_account_links: conflicting_accounts.len(),
            quarantined_join_keys: quarantined_links,
            safe_subject_links: safe_links,
            quarantine_rate_pct: if active_links == 0 {
                0.0
            } else {
                (quarantined_links as f64 / active_links as f64) * 100.0
            },
        },
        quarantine,
    }
}

/// The join population analytics queries may use: every subject that appears
/// only in collision-free links. Colliding subjects are quarantined out
/// before any analytics join runs.
pub fn safe_join_subjects(links: &[IdentityLinkView]) -> BTreeSet<Uuid> {
    let findings = detect_identity_collisions(links);
    // Recompute safe subjects from the findings directly
    let quarantined = links
        .iter()
        .filter(|link| {
            findings
                .quarantine
                .iter()
                .any(|entry| entry.join_key_hash == hash_join_key(&[&link.subject_id.to_string()]))
        })
        .map(|link| link.subject_id)
        .collect::<BTreeSet<_>>();
    links
        .iter()
        .map(|link| link.subject_id)
        .filter(|subject| !quarantined.contains(subject))
        .collect()
}

// ─── Service ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    AlreadyLinked,
    Collision,
}

#[derive(Clone)]
pub struct IdentityResolutionService {
    db: PgPool,
}

impl IdentityResolutionService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Links a pseudonymous subject to an account reference. Duplicate
    /// requests converge to `AlreadyLinked`; collisions are refused with an
    /// explicit outcome instead of corrupting the join graph, and the
    /// colliding references are quarantined immediately.
    pub async fn link_identity(
        &self,
        subject_id: Uuid,
        account_ref: Uuid,
    ) -> Result<LinkOutcome, ApiError> {
        let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;

        let existing: Option<Uuid> = sqlx::query_scalar(
            r#"
            SELECT account_ref FROM analytics_identity_links
            WHERE subject_id = $1 AND purpose = $2 AND status = 'active'
            "#,
        )
        .bind(subject_id)
        .bind(ANALYTICS_LINK_PURPOSE)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        if let Some(existing_account) = existing {
            if existing_account == account_ref {
                tx.commit().await.map_err(ApiError::database_error)?;
                crate::metrics::record_analytics_identity_link("link", "already_linked");
                return Ok(LinkOutcome::AlreadyLinked);
            }
            // Ambiguous: the subject already resolves to a different account.
            self.quarantine(
                &mut tx,
                None,
                CollisionKind::SubjectMultiAccount,
                &hash_join_key(&[&subject_id.to_string()]),
            )
            .await?;
            tx.commit().await.map_err(ApiError::database_error)?;
            crate::metrics::record_analytics_identity_link("link", "collision");
            crate::metrics::record_identity_collision(CollisionKind::SubjectMultiAccount.as_str());
            return Ok(LinkOutcome::Collision);
        }

        // Conflicting: the account already resolves to another subject.
        let colliding_subject: Option<Uuid> = sqlx::query_scalar(
            r#"
            SELECT subject_id FROM analytics_identity_links
            WHERE account_ref = $1 AND purpose = $2 AND status = 'active'
              AND subject_id <> $3
            LIMIT 1
            "#,
        )
        .bind(account_ref)
        .bind(ANALYTICS_LINK_PURPOSE)
        .bind(subject_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        if colliding_subject.is_some() {
            self.quarantine(
                &mut tx,
                None,
                CollisionKind::AccountMultiSubject,
                &hash_join_key(&[&account_ref.to_string()]),
            )
            .await?;
            tx.commit().await.map_err(ApiError::database_error)?;
            crate::metrics::record_analytics_identity_link("link", "collision");
            crate::metrics::record_identity_collision(CollisionKind::AccountMultiSubject.as_str());
            return Ok(LinkOutcome::Collision);
        }

        sqlx::query(
            r#"
            INSERT INTO analytics_identity_links
                (subject_id, account_ref, purpose, consent_state, status)
            VALUES ($1, $2, $3, 'granted', 'active')
            "#,
        )
        .bind(subject_id)
        .bind(account_ref)
        .bind(ANALYTICS_LINK_PURPOSE)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        tx.commit().await.map_err(ApiError::database_error)?;
        crate::metrics::record_analytics_identity_link("link", "linked");
        Ok(LinkOutcome::Linked)
    }

    /// Ends every active link of a subject. Idempotent: unlinking an
    /// already-unlinked subject succeeds without writing.
    pub async fn unlink_identity(&self, subject_id: Uuid) -> Result<(), ApiError> {
        let updated = sqlx::query(
            r#"
            UPDATE analytics_identity_links
            SET status = 'unlinked', ended_at = NOW(), updated_at = NOW()
            WHERE subject_id = $1 AND status = 'active'
            "#,
        )
        .bind(subject_id)
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        crate::metrics::record_analytics_identity_link(
            "unlink",
            if updated.rows_affected() > 0 {
                "unlinked"
            } else {
                "already_unlinked"
            },
        );
        Ok(())
    }

    async fn quarantine(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        report_id: Option<Uuid>,
        kind: CollisionKind,
        join_key_hash: &str,
    ) -> Result<(), ApiError> {
        sqlx::query(
            r#"
            INSERT INTO analytics_join_quarantine (report_id, quarantine_reason, join_key_hash)
            VALUES ($1, $2, $3)
            ON CONFLICT (quarantine_reason, join_key_hash) DO NOTHING
            "#,
        )
        .bind(report_id)
        .bind(kind.as_str())
        .bind(join_key_hash)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::database_error)?;
        crate::metrics::record_join_quarantine(kind.as_str());
        Ok(())
    }

    /// Loads the active link set for analysis (internal use only; results
    /// never leave the service as raw identifiers).
    async fn load_active_links(&self) -> Result<Vec<IdentityLinkView>, ApiError> {
        let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
            r#"
            SELECT subject_id, account_ref
            FROM analytics_identity_links
            WHERE status = 'active'
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        Ok(rows
            .into_iter()
            .map(|(subject_id, account_ref)| IdentityLinkView {
                subject_id,
                account_ref,
                purpose: ANALYTICS_LINK_PURPOSE.to_string(),
            })
            .collect())
    }

    /// Legacy provider reference collisions: the same (provider, provider_id)
    /// pointing at more than one account. Reported as counts and hashes only.
    async fn provider_reference_collisions(&self) -> Result<Vec<(String, i64)>, ApiError> {
        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            r#"
            SELECT provider, provider_id, COUNT(DISTINCT id)::BIGINT AS user_count
            FROM users
            WHERE provider IS NOT NULL AND provider_id IS NOT NULL
            GROUP BY provider, provider_id
            HAVING COUNT(DISTINCT id) > 1
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        Ok(rows
            .into_iter()
            .map(|(provider, provider_id, count)| {
                (hash_join_key(&[&provider, &provider_id]), count)
            })
            .collect())
    }

    /// Computes and persists one aggregate collision report with its
    /// quarantine entries. The returned value contains counts, a rate, and a
    /// status only — no subject, account, or provider identifiers.
    pub async fn compute_collision_report(&self, actor_id: Uuid) -> Result<Value, ApiError> {
        let links = self.load_active_links().await?;
        let provider_collisions = self.provider_reference_collisions().await?;

        let findings = detect_identity_collisions(&links);
        let mut quarantine_entries = findings.quarantine.clone();
        for (join_key_hash, _) in &provider_collisions {
            quarantine_entries.push(QuarantineEntry {
                kind: CollisionKind::ProviderReferenceCollision,
                join_key_hash: join_key_hash.clone(),
            });
        }

        let quarantine_rate = findings.report.quarantine_rate_pct;
        let status = if quarantine_entries.is_empty() {
            "healthy"
        } else if quarantine_rate > 10.0 {
            "critical"
        } else {
            "degraded"
        };

        let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;
        let report: Value = sqlx::query_scalar(
            r#"
            INSERT INTO analytics_identity_collision_reports
                (active_links, ambiguous_subject_links, conflicting_account_links,
                 provider_reference_collisions, quarantined_join_keys, safe_subject_links,
                 quarantine_rate_pct, status, computed_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING jsonb_build_object(
                'report_id', id,
                'measured_at', measured_at,
                'active_links', active_links,
                'ambiguous_subject_links', ambiguous_subject_links,
                'conflicting_account_links', conflicting_account_links,
                'provider_reference_collisions', provider_reference_collisions,
                'quarantined_join_keys', quarantined_join_keys,
                'safe_subject_links', safe_subject_links,
                'quarantine_rate_pct', quarantine_rate_pct,
                'status', status)
            "#,
        )
        .bind(findings.report.active_links as i64)
        .bind(findings.report.ambiguous_subject_links as i64)
        .bind(findings.report.conflicting_account_links as i64)
        .bind(provider_collisions.len() as i64)
        .bind(quarantine_entries.len() as i64)
        .bind(findings.report.safe_subject_links as i64)
        .bind(quarantine_rate)
        .bind(status)
        .bind(actor_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        let report_id: Uuid = serde_json::from_value::<HashMap<String, Value>>(
            serde_json::to_value(&report).unwrap_or_default(),
        )
        .ok()
        .and_then(|map| map.get("report_id").cloned())
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_else(Uuid::new_v4);

        for entry in &quarantine_entries {
            sqlx::query(
                r#"
                INSERT INTO analytics_join_quarantine (report_id, quarantine_reason, join_key_hash)
                VALUES ($1, $2, $3)
                ON CONFLICT (quarantine_reason, join_key_hash) DO NOTHING
                "#,
            )
            .bind(report_id)
            .bind(entry.kind.as_str())
            .bind(&entry.join_key_hash)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;
            crate::metrics::record_join_quarantine(entry.kind.as_str());
        }
        for kind in [
            CollisionKind::SubjectMultiAccount,
            CollisionKind::AccountMultiSubject,
            CollisionKind::ProviderReferenceCollision,
        ] {
            crate::metrics::record_identity_collision(kind.as_str());
        }

        tx.commit().await.map_err(ApiError::database_error)?;

        tracing::info!(
            status = status,
            active_links = findings.report.active_links,
            quarantined_join_keys = quarantine_entries.len(),
            quarantine_rate_pct = quarantine_rate,
            "Identity-resolution collision report computed"
        );
        Ok(report)
    }

    /// Recent aggregate reports (counts and statuses only).
    pub async fn list_collision_reports(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'report_id', id,
                'measured_at', measured_at,
                'active_links', active_links,
                'ambiguous_subject_links', ambiguous_subject_links,
                'conflicting_account_links', conflicting_account_links,
                'provider_reference_collisions', provider_reference_collisions,
                'quarantined_join_keys', quarantined_join_keys,
                'safe_subject_links', safe_subject_links,
                'quarantine_rate_pct', quarantine_rate_pct,
                'status', status)
            FROM analytics_identity_collision_reports
            ORDER BY measured_at DESC
            LIMIT 50
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Quarantine summary grouped by reason: aggregate counts only.
    pub async fn quarantine_summary(&self) -> Result<Value, ApiError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            r#"
            SELECT quarantine_reason, COUNT(*)::BIGINT
            FROM analytics_join_quarantine
            GROUP BY quarantine_reason
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        let by_reason: serde_json::Map<String, Value> = rows
            .iter()
            .map(|(reason, count)| (reason.clone(), Value::from(*count)))
            .collect();
        let total: i64 = rows.iter().map(|(_, count)| *count).sum();
        Ok(serde_json::json!({
            "total_quarantined_joins": total,
            "by_reason": Value::Object(by_reason),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(subject: Uuid, account: Uuid) -> IdentityLinkView {
        IdentityLinkView {
            subject_id: subject,
            account_ref: account,
            purpose: ANALYTICS_LINK_PURPOSE.to_string(),
        }
    }

    fn uuid(byte: u8) -> Uuid {
        Uuid::parse_str(&format!("00000000-0000-0000-0000-{:012x}", byte as u64)).unwrap()
    }

    #[test]
    fn collision_free_links_are_safe_and_reported_healthy() {
        let links = vec![
            link(uuid(1), uuid(11)),
            link(uuid(2), uuid(12)),
            link(uuid(3), uuid(13)),
        ];
        let findings = detect_identity_collisions(&links);
        assert_eq!(findings.report.active_links, 3);
        assert_eq!(findings.report.safe_subject_links, 3);
        assert_eq!(findings.report.quarantined_join_keys, 0);
        assert_eq!(findings.report.quarantine_rate_pct, 0.0);
        assert!(findings.quarantine.is_empty());
        let safe = safe_join_subjects(&links);
        assert_eq!(safe.len(), 3);
    }

    #[test]
    fn ambiguous_subject_is_quarantined_out_of_joins() {
        let subject = uuid(1);
        let links = vec![
            link(subject, uuid(11)),
            link(subject, uuid(12)),
            link(uuid(2), uuid(13)),
        ];
        let findings = detect_identity_collisions(&links);
        assert_eq!(findings.report.ambiguous_subject_links, 1);
        assert_eq!(findings.report.quarantined_join_keys, 2);
        assert_eq!(findings.report.safe_subject_links, 1);
        assert!(findings
            .quarantine
            .iter()
            .any(|entry| entry.kind == CollisionKind::SubjectMultiAccount));
        let safe = safe_join_subjects(&links);
        assert!(safe.contains(&uuid(2)));
        assert!(!safe.contains(&subject));
    }

    #[test]
    fn conflicting_account_is_quarantined_out_of_joins() {
        let account = uuid(11);
        let links = vec![
            link(uuid(1), account),
            link(uuid(2), account),
            link(uuid(3), uuid(13)),
        ];
        let findings = detect_identity_collisions(&links);
        assert_eq!(findings.report.conflicting_account_links, 1);
        assert_eq!(findings.report.quarantined_join_keys, 2);
        let safe = safe_join_subjects(&links);
        assert!(safe.contains(&uuid(3)));
        assert!(!safe.contains(&uuid(1)));
        assert!(!safe.contains(&uuid(2)));
    }

    #[test]
    fn quarantine_rate_reflects_the_share_of_unsafe_links() {
        let links = vec![
            link(uuid(1), uuid(11)),
            link(uuid(1), uuid(12)),
            link(uuid(2), uuid(13)),
            link(uuid(3), uuid(14)),
            link(uuid(4), uuid(15)),
        ];
        let findings = detect_identity_collisions(&links);
        assert_eq!(findings.report.quarantined_join_keys, 2);
        assert!((findings.report.quarantine_rate_pct - 40.0).abs() < 1e-9);
    }

    #[test]
    fn join_key_hashes_never_carry_raw_identifiers_and_are_stable() {
        let first = hash_join_key(&["subject-a", "account-b"]);
        assert_eq!(first, hash_join_key(&["subject-a", "account-b"]));
        assert_ne!(first, hash_join_key(&["subject-a", "account-c"]));
        // Separator injection cannot forge another key.
        assert_ne!(hash_join_key(&["a\0b", "c"]), hash_join_key(&["a", "b\0c"]));
        let entries = detect_identity_collisions(&[link(uuid(1), uuid(11))]).quarantine;
        assert!(entries.is_empty());
    }

    #[test]
    fn aggregate_report_fields_exclude_raw_identifiers_by_construction() {
        // The serialized report exposes counters and rates only.
        let links = vec![link(uuid(1), uuid(11)), link(uuid(1), uuid(12))];
        let report = detect_identity_collisions(&links).report;
        let serialized = serde_json::to_string(&report).unwrap();
        assert!(!serialized.contains("00000000-0000-0000-0000-00000000000"));
        for expected in [
            "active_links",
            "ambiguous_subject_links",
            "conflicting_account_links",
            "quarantined_join_keys",
            "safe_subject_links",
            "quarantine_rate_pct",
        ] {
            assert!(serialized.contains(expected), "missing field {expected}");
        }
    }
}
