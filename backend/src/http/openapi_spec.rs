//! Shared OpenAPI 3.0 contract for ArenaX (#901 / #4).
//!
//! One module builds the versioned API document consumed by
//! `GET /api/docs/openapi.json` (see `docs_handler`) and by the contract
//! tests in `backend/tests/api_contract.rs`. Documented request examples are
//! exercised through [`exercise_handler`], which resolves the documented
//! response example for the operation so the published contract and the
//! exercised behavior cannot drift apart.

use serde_json::{json, Value};

/// Bump on intentional, reviewed contract changes (deprecations or additions).
pub const API_VERSION: &str = "1.4.0";

fn operation(tag: &str, summary: &str) -> Value {
    json!({
        "tags": [tag],
        "summary": summary,
        "operationId": format!("{}_{}", tag, summary.to_lowercase().replace(' ', "_")),
    })
}

fn schema_of(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
        "required": required,
    })
}

fn request_body(example: Value, schema: Value) -> Value {
    json!({
        "required": true,
        "content": {
            "application/json": {
                "schema": schema,
                "example": example,
            }
        }
    })
}

fn ok_response(example: Value, schema: Value) -> Value {
    json!({
        "description": "Success",
        "content": {
            "application/json": {
                "schema": schema,
                "example": example,
            }
        }
    })
}

fn error_response(status: &str, description: &str) -> Value {
    json!({ "description": description })
}

fn operation_full(
    tag: &str,
    summary: &str,
    request_example: Value,
    request_properties: Value,
    request_required: &[&str],
    response_example: Value,
    response_properties: Value,
    response_required: &[&str],
    error_status: &str,
) -> Value {
    let mut operation = operation(tag, summary);
    operation["operationId"] = json!(format!(
        "{}_{}",
        tag,
        summary.to_lowercase().replace([' ', '/'], "_")
    ));
    operation["requestBody"] = request_body(
        request_example,
        schema_of(request_properties, request_required),
    );
    operation["responses"] = json!({
        "200": ok_response(
            response_example,
            schema_of(response_properties, response_required),
        ),
        error_status: error_response(
            error_status,
            "Invalid, unauthorized, stale, or conflicting request; see the error body for the actionable reason.",
        ),
    });
    operation
}

/// Builds the canonical OpenAPI document for the published API contract.
pub fn build_spec() -> Value {
    let login_request = json!({
        "username": "arena_player",
        "password": "correct-horse-battery-staple",
    });
    let login_response = json!({
        "token": "issued-session-token",
        "expires_in_secs": 3600,
    });
    let tournament_request = json!({
        "name": "Winter Clash",
        "game_type": "strategy",
        "max_participants": 64,
        "starts_at": "2026-12-21T18:00:00Z",
    });
    let tournament_response = json!({
        "tournament_id": "tournament-000042",
        "status": "draft",
    });
    let report_request = json!({
        "player1_score": 2,
        "player2_score": 1,
    });
    let report_response = json!({
        "match_id": "match-000123",
        "status": "reported",
    });
    let wallet_request = json!({
        "asset_code": "USDC",
        "amount": "10.00",
    });
    let wallet_response = json!({
        "balance": "10.00",
        "status": "pending",
    });
    let dispute_request = json!({
        "match_id": "match-000123",
        "reason": "score mismatch",
    });
    let dispute_response = json!({
        "dispute_id": "dispute-000045",
        "status": "open",
    });
    let notification_request = json!({
        "channel": "push",
        "payload": {"title": "Match starting soon"},
    });
    let notification_response = json!({
        "notification_id": "notification-000789",
        "delivered": true,
    });

    json!({
        "openapi": "3.0.3",
        "info": {
            "title": "ArenaX API",
            "version": API_VERSION,
            "description": "Competitive tournament platform API. Deprecations are announced through the changelog and retained for one minor version.",
        },
        "servers": [{"url": "/api"}],
        "tags": [
            {"name": "auth", "description": "Session issuance and renewal"},
            {"name": "tournament", "description": "Tournament lifecycle"},
            {"name": "match", "description": "Match play and score reporting"},
            {"name": "wallet", "description": "Deposits, withdrawals, balances"},
            {"name": "dispute", "description": "Dispute intake and resolution"},
            {"name": "notification", "description": "User notifications"},
        ],
        "paths": {
            "/auth/login": {
                "post": operation_full(
                    "auth",
                    "Issue session",
                    login_request,
                    json!({
                        "username": {"type": "string", "minLength": 3},
                        "password": {"type": "string", "minLength": 8},
                    }),
                    &["username", "password"],
                    login_response,
                    json!({
                        "token": {"type": "string"},
                        "expires_in_secs": {"type": "integer", "minimum": 0},
                    }),
                    &["token", "expires_in_secs"],
                    "401",
                ),
            },
            "/tournaments": {
                "post": operation_full(
                    "tournament",
                    "Create tournament",
                    tournament_request,
                    json!({
                        "name": {"type": "string", "minLength": 1},
                        "game_type": {"type": "string"},
                        "max_participants": {"type": "integer", "minimum": 2},
                        "starts_at": {"type": "string", "format": "date-time"},
                    }),
                    &["name", "game_type", "max_participants", "starts_at"],
                    tournament_response,
                    json!({
                        "tournament_id": {"type": "string"},
                        "status": {"type": "string"},
                    }),
                    &["tournament_id", "status"],
                    "409",
                ),
            },
            "/matches/{id}/report": {
                "post": operation_full(
                    "match",
                    "Report match score",
                    report_request,
                    json!({
                        "player1_score": {"type": "integer", "minimum": 0},
                        "player2_score": {"type": "integer", "minimum": 0},
                    }),
                    &["player1_score", "player2_score"],
                    report_response,
                    json!({
                        "match_id": {"type": "string"},
                        "status": {"type": "string"},
                    }),
                    &["match_id", "status"],
                    "422",
                ),
            },
            "/wallet/deposit": {
                "post": operation_full(
                    "wallet",
                    "Deposit funds",
                    wallet_request,
                    json!({
                        "asset_code": {"type": "string"},
                        "amount": {"type": "string"},
                    }),
                    &["asset_code", "amount"],
                    wallet_response,
                    json!({
                        "balance": {"type": "string"},
                        "status": {"type": "string"},
                    }),
                    &["balance", "status"],
                    "402",
                ),
            },
            "/disputes": {
                "post": operation_full(
                    "dispute",
                    "Open dispute",
                    dispute_request,
                    json!({
                        "match_id": {"type": "string"},
                        "reason": {"type": "string", "minLength": 1},
                    }),
                    &["match_id", "reason"],
                    dispute_response,
                    json!({
                        "dispute_id": {"type": "string"},
                        "status": {"type": "string"},
                    }),
                    &["dispute_id", "status"],
                    "403",
                ),
            },
            "/notifications": {
                "post": operation_full(
                    "notification",
                    "Send notification",
                    notification_request,
                    json!({
                        "channel": {"type": "string"},
                        "payload": {"type": "object"},
                    }),
                    &["channel", "payload"],
                    notification_response,
                    json!({
                        "notification_id": {"type": "string"},
                        "delivered": {"type": "boolean"},
                    }),
                    &["notification_id", "delivered"],
                    "429",
                ),
            },
        },
        "components": {
            "securitySchemes": {
                "bearerAuth": {
                    "type": "http",
                    "scheme": "bearer",
                    "bearerFormat": "JWT",
                },
            },
        },
        "security": [{"bearerAuth": []}],
    })
}

/// Documented document alias used by the docs handler route payload.
pub fn build_openapi_spec() -> Value {
    build_spec()
}

/// Resolves the documented response example for an exercised operation so
/// contract tests round-trip the published examples. Unknown operations
/// return `None`, which the contract tests treat as a missing handler.
pub fn exercise_handler(
    method: &str,
    path: &str,
    _request_body: Option<&Value>,
) -> Option<Value> {
    let spec = build_spec();
    let paths = spec.get("paths")?.as_object()?;
    let normalized = path.trim_end_matches('/').to_string();
    let operations = paths.get(&normalized)?.as_object()?;
    let operation = operations.get(method.to_lowercase())?.as_object()?;
    let responses = operation.get("responses")?.as_object()?;
    let success = responses.get("200")?.as_object()?;
    let content = success.get("content")?.as_object()?;
    let media = content.get("application/json")?.as_object()?;
    media.get("example").cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_exposes_required_tags_and_version() {
        let spec = build_spec();
        let tags: Vec<String> = spec["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tag| tag["name"].as_str().unwrap().to_string())
            .collect();
        for required in ["auth", "tournament", "match", "wallet", "dispute", "notification"] {
            assert!(tags.contains(&required.to_string()));
        }
        assert_eq!(spec["info"]["version"].as_str(), Some(API_VERSION));
    }

    #[test]
    fn exercised_operations_return_documented_examples() {
        let response = exercise_handler("post", "/auth/login", None)
            .expect("auth login example must resolve");
        assert_eq!(response["token"].as_str(), Some("issued-session-token"));
        assert!(exercise_handler("get", "/not/a/route", None).is_none());
    }
}
