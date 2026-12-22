# Game-Studio Integration Keys

Owner: ArenaX Platform Security. Operators use this workflow to register game
studios, provision scoped adapter credentials, rotate them with an overlap
window, revoke them immediately, and review a secret-free audit trail.

Implementation: `backend/src/service/studio_key_service.rs` (lifecycle and
verification) and `backend/src/http/studio_handler.rs` (HTTP API).

## Routes

All management routes are mounted under `/api/v1/studios`, require operator
authentication (`admin` or `super_admin`) through both the shared authorization
policy (`security/authorization-policy.json`) and the handler claims check, and
return JSON with camelCase field names.

| Method | Path | Purpose | Success status |
| --- | --- | --- | --- |
| `POST` | `/api/v1/studios/register` | Register a studio and issue its initial key | `201` |
| `POST` | `/api/v1/studios/{studio_id}/keys` | Provision an additional scoped key | `201` |
| `GET` | `/api/v1/studios/{studio_id}/keys` | List key metadata (never key material) | `200` |
| `POST` | `/api/v1/studios/{studio_id}/keys/{key_id}/rotate` | Rotate a key with an overlap window | `200` |
| `POST` | `/api/v1/studios/{studio_id}/keys/{key_id}/revoke` | Revoke a key immediately | `200` |
| `GET` | `/api/v1/studios/{studio_id}/audit` | List lifecycle and rejection audit events | `200` |

Registration requires an `Idempotency-Key` header (1-256 non-control ASCII
characters). Replaying the same key with the same operator and request body
returns the original response without creating another studio, key, or audit
event. Reusing the key with a different body returns `409
idempotency_conflict`.

## Supported scopes

Keys only authorize explicitly granted scopes:

| Scope | Intended use |
| --- | --- |
| `adapter:events` | Submit adapter events |
| `adapter:health` | Submit adapter health checks |
| `adapter:read` | Read adapter configuration/status |
| `studio:read` | Read studio-owned integration metadata |

Registration defaults to `["adapter:events", "adapter:health"]` when `scopes`
is omitted or empty. Additional keys and rotation overrides require at least
one explicit supported scope. Unknown scopes are rejected with `422
validation_error`.

## Operator workflow

### 1. Register a studio

```bash
curl -X POST https://api.arenax.example/api/v1/studios/register \
  -H "Authorization: Bearer $OPERATOR_TOKEN" \
  -H "Content-Type: application/json" \
  -H "Idempotency-Key: register-studio-arena-1" \
  -d '{
    "name": "Arena Studio",
    "callbackUrl": "https://studio.example.com/adapter/events",
    "adapterVersion": "1.0.0",
    "gameBuildVersion": "2.3.1",
    "scopes": ["adapter:events", "adapter:health"]
  }'
```

The `201` response contains `studioId`, `keyId`, `adapterSecret`,
`keyPrefix`, `scopes`, and `createdAt`. `adapterSecret` is shown only in
registration, provisioning, and rotation responses (and in a byte-identical
idempotent registration replay); it is never present in list, audit, or error
responses.

Validation rules:

- `callbackUrl` must use `https://`, include a host, and contain no embedded
  credentials, whitespace, or control characters.
- `adapterVersion` and `gameBuildVersion` must be numeric semantic versions
  (`major.minor` or `major.minor.patch`).
- `name` must be non-empty, at most 128 characters, and contain no control
  characters.

### 2. Provision an additional key

```bash
curl -X POST https://api.arenax.example/api/v1/studios/$STUDIO_ID/keys \
  -H "Authorization: Bearer $OPERATOR_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{
    "scopes": ["adapter:health", "adapter:read"],
    "expiresAt": "2026-12-31T00:00:00Z"
  }'
```

`expiresAt` is optional and must be in the future. Each key is independent and
audited as `key_provisioned`.

### 3. Rotate with an overlap window

```bash
curl -X POST https://api.arenax.example/api/v1/studios/$STUDIO_ID/keys/$KEY_ID/rotate \
  -H "Authorization: Bearer $OPERATOR_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{
    "overlapSeconds": 86400,
    "reason": "scheduled quarterly rotation",
    "scopes": ["adapter:events", "adapter:health"]
  }'
```

- Only an `active` key can be rotated. The previous key transitions to
  `overlapping` and is accepted until `oldKeyExpiresAt`, which is the earlier of
  its own absolute expiry and `now + overlapSeconds`.
- `overlapSeconds` defaults to `86400` (24 hours), and must be between `0` and
  `604800` (7 days). A value of `0` expires the old key immediately.
- The new key is `active`, records `rotatedFromKeyId`, and the old key records
  `replacedBy` in subsequent key listings.
- `scopes` and `expiresAt` may be supplied to change the new key's scope or
  lifetime; otherwise the old key's values are carried forward.
- The new `adapterSecret` is returned once in this response. The response
  includes `rotatedFromKeyId`, `oldKeyExpiresAt`, and `overlapSeconds` so
  operators can coordinate a cutover before the old key expires.

Once the overlap elapses, verifying the old key returns `401 key_expired` and
emits a `key_expired` audit event. Concurrent rotations of the same key have a
single winner; the losers receive a conflict response.

### 4. Revoke immediately

```bash
curl -X POST https://api.arenax.example/api/v1/studios/$STUDIO_ID/keys/$KEY_ID/revoke \
  -H "Authorization: Bearer $OPERATOR_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"reason": "credential exposed"}'
```

Revocation takes effect immediately, captures `revokedAt`, `revokedBy`, and the
reason, and emits exactly one `key_revoked` audit event. Revoking an already
revoked key is idempotent and returns `alreadyRevoked: true` without appending a
duplicate audit event. Rotation and revocation reject keys from another studio.

### 5. Inspect keys and audit events

```bash
curl https://api.arenax.example/api/v1/studios/$STUDIO_ID/keys \
  -H "Authorization: Bearer $OPERATOR_TOKEN"

curl https://api.arenax.example/api/v1/studios/$STUDIO_ID/audit \
  -H "Authorization: Bearer $OPERATOR_TOKEN"
```

Key listings contain metadata only: key ID, safe `keyPrefix`, scopes, state,
timestamps, rotation links, and revocation metadata. Audit events cover
`studio_registered`, `key_provisioned`, `key_rotated`, `key_revoked`,
`key_expired`, and `key_verification_rejected`; rejected events carry a stable
`detail` such as `missing_credential`, `invalid_key`, `key_expired`,
`key_revoked`, or `insufficient_scope:<scope>` and never contain credentials.

## Key material and storage

- Generated secrets have the `axs_` prefix and 256 bits of random entropy.
- Secrets are returned only in create/provision/rotate responses (and matching
  idempotent registration replay). Service responses and stored key records
  implement custom `Debug` that redacts `adapterSecret` and verifier values.
- Stored key records contain a domain-separated SHA-256 verifier and
  operator-facing metadata, never plaintext key material. Debug and serialized
  output never expose the verifier.
- Registration idempotency stores only a request fingerprint, the protected
  vault reference, and safe response metadata. The `SecretVault` boundary is
  used to protect the original secret and reveal it for an idempotent replay;
  production deployments should back it with the platform secret manager. The
  default `InMemorySecretVault` and service state are process-local.
- Audit records contain actor IDs, key IDs, timestamps, states, and operator
  reasons/details. Do not put secrets or unnecessary personal data in reasons.
- Key management failures echo only stable codes and field names; validation
  errors never echo supplied secret material.

## Adapter authentication checks

Adapters verify incoming credentials through
`StudioKeyService::verify_key(studio_id, credential, required_scope)`:

1. Missing or blank credentials return `401 missing_credential`.
2. Unknown credentials, or a valid credential presented for another studio,
   return `401 invalid_key` and append a rejection audit event.
3. Revoked keys return `403 key_revoked`; expired or past-overlap keys return
   `401 key_expired`.
4. A key without the required scope returns `403 insufficient_scope` and logs
   the missing scope.
5. Successful checks record `lastUsedAt` and an authenticated key identity.

Operators can sweep overdue keys with `StudioKeyService::expire_overdue_keys`;
verification and key listing also enforce expiry lazily and audit each
transition once.

## Error responses

Errors serialize as `{"code", "message", "status", "retryable"}`.

| HTTP status | Code | Retryable | Meaning |
| --- | --- | --- | --- |
| 400 | `malformed_request` | no | Empty or malformed JSON body |
| 401 | `unauthorized` | no | Missing or invalid caller identity |
| 401 | `missing_credential` / `invalid_key` / `key_expired` | no | Adapter key verification failed |
| 403 | `operator_required` | no | Caller lacks `admin` / `super_admin` |
| 403 | `key_revoked` / `insufficient_scope` | no | Key revoked or missing required scope |
| 404 | `studio_not_found` / `key_not_found` | no | Unknown studio or key for that studio |
| 409 | `idempotency_conflict` | no | Idempotency key reused with a different request |
| 409 | `invalid_studio_state` / `invalid_key_state` | no | Studio suspended/deprecated or key not active |
| 422 | `validation_error` | no | Invalid field, scope, expiry, version, or URL |
| 500 | `secret_storage_error` | yes | Vault operation failed; retry after storage recovers |
| 500 | `internal_error` | no | Internal service state failure |

## Tests

Focused integration coverage lives in
`backend/tests/studio_key_lifecycle.rs` and covers registration idempotency
(including concurrent retries), validation, provisioning, overlap rotation,
concurrent rotation, revocation, verification rejection paths, absolute expiry
and sweeping, vault failure handling, operator authorization, secret
redaction, and audit assertions.

```bash
cd backend
SQLX_OFFLINE=true cargo test --test studio_key_lifecycle
SQLX_OFFLINE=true cargo test --lib service::studio_key_service
```
