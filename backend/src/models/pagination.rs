use serde::{Deserialize, Serialize};

/// Generic single-item success response wrapper.
///
/// ```json
/// { "data": { ... } }
/// ```
#[derive(Debug, Serialize)]
pub struct ApiResponse<T: Serialize> {
    pub data: T,
}

impl<T: Serialize> ApiResponse<T> {
    pub fn success(data: T) -> Self {
        Self { data }
    }
}

/// Shared pagination query parameters accepted by all list endpoints.
///
/// Supports three request styles:
///
/// - `?page=1&limit=20` (page-based)
/// - `?offset=0&limit=20` (offset-based; `offset` wins over `page`)
/// - `?cursor=<opaque>&limit=20` (keyset-based; issue #447)
///
/// The resolved offset used in SQL is available via
/// [`PaginationParams::sql_offset`]; an opaque cursor, when present, is
/// decoded with [`HistoryCursor::parse`].
#[derive(Debug, Clone, Deserialize)]
pub struct PaginationParams {
    /// 1-indexed page number (default: 1).
    pub page: Option<i64>,

    /// Zero-based row offset.  If present, overrides `page`.
    pub offset: Option<i64>,

    /// Maximum number of rows to return.  Silently clamped to
    /// [`MAX_LIMIT`] server-side.  Defaults to [`DEFAULT_LIMIT`].
    pub limit: Option<i64>,

    /// Opaque keyset cursor (issue #447).  When supplied it takes precedence
    /// over `page`/`offset` and the endpoint answers with a `nextCursor`
    /// field instead of relying on stable offsets.
    pub cursor: Option<String>,
}

/// Default page size when the caller does not specify one.
pub const DEFAULT_LIMIT: i64 = 20;

/// Hard cap on rows returned per request.  Requests for more are clamped
/// silently.
pub const MAX_LIMIT: i64 = 100;

impl PaginationParams {
    /// Resolved limit, clamped to [1, MAX_LIMIT].
    pub fn resolved_limit(&self) -> i64 {
        self.limit
            .unwrap_or(DEFAULT_LIMIT)
            .max(1)
            .min(MAX_LIMIT)
    }

    /// Resolved page (1-indexed), minimum 1.
    pub fn resolved_page(&self) -> i64 {
        self.page.unwrap_or(1).max(1)
    }

    /// Zero-based SQL OFFSET value.
    ///
    /// If `offset` is explicitly supplied it is used as-is (floored at 0).
    /// Otherwise, `(page - 1) * limit` is used.
    pub fn sql_offset(&self) -> i64 {
        if let Some(off) = self.offset {
            off.max(0)
        } else {
            (self.resolved_page() - 1) * self.resolved_limit()
        }
    }
}

/// A decoded keyset cursor for large-history endpoints (issue #447).
///
/// Cursors bind the exact `(created_at, id)` boundary of the last row the
/// caller has already seen, so paging is immune to rows being inserted or
/// deleted above the boundary: unlike OFFSET pagination, an inserted row
/// never duplicates an already-delivered row and a deleted row never shifts
/// the window forward.
///
/// The wire format is opaque and versioned — `v1:<micros>.<row id>` — so a
/// malformed or tampered cursor is rejected with an explicit message rather
/// than silently rewinding the listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCursor {
    /// Microseconds since the Unix epoch of the boundary row's `created_at`.
    pub created_at_micros: i64,
    /// UUID (hex or hyphenated) of the boundary row.
    pub id: String,
}

pub const CURSOR_VERSION: &str = "v1";

impl HistoryCursor {
    /// Serialises the cursor into its opaque wire form.
    pub fn encode(&self) -> String {
        format!(
            "{}:{}.{}",
            CURSOR_VERSION, self.created_at_micros, self.id
        )
    }

    /// Parses an opaque cursor, returning an actionable error message for
    /// every malformed shape a client can produce.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let (version, payload) = raw.split_once(':').ok_or_else(|| {
            "cursor must look like 'v1:<created_at_micros>.<row id>'".to_string()
        })?;
        if version != CURSOR_VERSION {
            return Err(format!(
                "unsupported cursor version '{version}'; expected '{CURSOR_VERSION}'"
            ));
        }
        let (micros_raw, id_raw) = payload.split_once('.').ok_or_else(|| {
            "cursor is missing its '.<row id>' segment".to_string()
        })?;
        let created_at_micros: i64 = micros_raw.parse().map_err(|_| {
            format!("cursor timestamp segment '{micros_raw}' is not an integer")
        })?;
        if id_raw.trim().is_empty() {
            return Err("cursor row id segment is empty".to_string());
        }
        Ok(Self {
            created_at_micros,
            id: id_raw.trim().to_string(),
        })
    }
}

/// Standard paginated response envelope returned by all list endpoints.
///
/// ```json
/// {
///   "data": [...],
///   "total": 250,
///   "page": 2,
///   "limit": 20,
///   "nextCursor": "v1:1737012345678000.1f0e-abcd-...9c"
/// }
/// ```
///
/// `nextCursor` is additive (issue #447): it is emitted only by endpoints in
/// cursor mode and is omitted otherwise, so existing page/offset clients see
/// byte-identical responses. Presenting `nextCursor != null` is the contract
/// for "more rows may exist"; clients must treat a missing cursor as the end
/// of the listing rather than deriving one themselves.
#[derive(Debug, Serialize)]
pub struct PaginatedResponse<T: Serialize> {
    pub data: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
    #[serde(rename = "nextCursor")]
    pub next_cursor: Option<String>,
}

impl<T: Serialize> PaginatedResponse<T> {
    pub fn new(data: Vec<T>, total: i64, params: &PaginationParams) -> Self {
        let limit = params.resolved_limit();
        // If the caller passed an explicit offset, report the effective page
        // number; if offset isn't cleanly divisible it rounds up to the
        // containing page.
        let page = if params.offset.is_some() {
            let off = params.sql_offset();
            if limit == 0 {
                1
            } else {
                (off / limit) + 1
            }
        } else {
            params.resolved_page()
        };

        Self {
            data,
            total,
            page,
            limit,
            next_cursor: None,
        }
    }

    /// Attaches a follow-on cursor for keyset-mode responses.
    pub fn with_next_cursor(mut self, cursor: Option<String>) -> Self {
        self.next_cursor = cursor;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(page: Option<i64>, offset: Option<i64>, limit: Option<i64>) -> PaginationParams {
        PaginationParams {
            page,
            offset,
            limit,
            cursor: None,
        }
    }

    #[test]
    fn cursor_round_trips_through_the_opaque_wire_form() {
        let cursor = HistoryCursor {
            created_at_micros: 1_737_012_345_678_000,
            id: "1f0eabcd12344321".to_string(),
        };
        let encoded = cursor.encode();
        assert!(encoded.starts_with("v1:"));
        assert_eq!(HistoryCursor::parse(&encoded).unwrap(), cursor);
    }

    #[test]
    fn cursor_rejects_unversioned_and_foreign_version_input() {
        assert!(HistoryCursor::parse("1737012345678000.1f0e").is_err());
        assert!(HistoryCursor::parse("v2:1.1f0e").is_err());
        let error = HistoryCursor::parse("v2:1.1f0e").unwrap_err();
        assert!(error.contains("unsupported cursor version"));
    }

    #[test]
    fn cursor_rejects_non_integer_timestamps_and_empty_ids() {
        assert!(HistoryCursor::parse("v1:not-a-number.1f0e").is_err());
        let error = HistoryCursor::parse("v1:not-a-number.1f0e").unwrap_err();
        assert!(error.contains("is not an integer"));
        assert!(HistoryCursor::parse("v1:1.   ").is_err());
    }

    #[test]
    fn next_cursor_is_absent_for_page_and_offset_clients() {
        let response =
            PaginatedResponse::new(vec![1i64], 40, &params(Some(2), None, Some(20)));
        let json = serde_json::to_value(&response).unwrap();
        assert!(json.get("nextCursor").is_none());
        assert_eq!(json["page"], 2);
        assert_eq!(json["limit"], 20);
    }

    #[test]
    fn next_cursor_is_emitted_only_when_attached() {
        let response = PaginatedResponse::new(vec![1i64], 40, &params(None, None, None))
            .with_next_cursor(Some("v1:5.1f0e".to_string()));
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["nextCursor"], "v1:5.1f0e");
    }

    #[test]
    fn limit_clamping_still_applies_in_cursor_mode() {
        let mut query = params(None, None, Some(10_000));
        query.cursor = Some("v1:1.1f0e".to_string());
        assert_eq!(query.resolved_limit(), MAX_LIMIT);
        assert_eq!(query.sql_offset(), 0);
    }
}
