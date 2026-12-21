/**
 * Local form draft persistence with explicit expiry, privacy boundaries,
 * stale-server-version detection, and conflict-safe restore.
 *
 * Privacy/ownership:
 * - Drafts are stored in localStorage only (never sent to server automatically).
 * - Keys are namespaced per user scope + form + resource to avoid cross-account leaks.
 * - Sensitive fields must be excluded by the caller via `redact`.
 * - Drafts expire automatically (default 24h) and are purged on read when stale.
 */

export const FORM_DRAFT_VERSION = 1;
export const DEFAULT_DRAFT_TTL_MS = 24 * 60 * 60 * 1000;
const MAX_DRAFT_BYTES = 64 * 1024;

export type DraftConflictReason =
  | "none"
  | "server_newer"
  | "local_newer"
  | "diverged"
  | "missing_base_version";

export interface FormDraftEnvelope<T> {
  version: typeof FORM_DRAFT_VERSION;
  formKey: string;
  userScope: string;
  resourceId: string | null;
  /** Server version/updatedAt observed when draft was created. */
  baseVersion: string | null;
  savedAt: string;
  expiresAt: string;
  /** Redacted form data only. */
  data: T;
  checksum: string;
}

export interface DraftLoadResult<T> {
  status: "missing" | "expired" | "invalid" | "ok";
  draft?: FormDraftEnvelope<T>;
}

export interface DraftConflict<T> {
  reason: DraftConflictReason;
  serverVersion: string | null;
  draftBaseVersion: string | null;
  serverData: T;
  localData: T;
}

function storageAvailable(): boolean {
  if (typeof window === "undefined") return false;
  try {
    const k = "__arenax_draft_probe__";
    window.localStorage.setItem(k, "1");
    window.localStorage.removeItem(k);
    return true;
  } catch {
    return false;
  }
}

function stableStringify(value: unknown): string {
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(",")}]`;
  const obj = value as Record<string, unknown>;
  const keys = Object.keys(obj).sort();
  return `{${keys.map((k) => JSON.stringify(k) + ":" + stableStringify(obj[k])).join(",")}}`;
}

function checksum(value: unknown): string {
  // Lightweight non-crypto checksum for corruption detection (not security).
  const s = stableStringify(value);
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0).toString(16);
}

export function draftStorageKey(formKey: string, userScope: string, resourceId?: string | null): string {
  const safe = (v: string) => v.replace(/[^a-zA-Z0-9._:-]/g, "_").slice(0, 120);
  return `arenax:draft:v1:${safe(userScope || "anon")}:${safe(formKey)}:${safe(resourceId ?? "new")}`;
}

export function saveFormDraft<T>(args: {
  formKey: string;
  userScope: string;
  resourceId?: string | null;
  baseVersion?: string | null;
  data: T;
  ttlMs?: number;
  now?: Date;
}): { ok: boolean; key: string; reason?: string } {
  const key = draftStorageKey(args.formKey, args.userScope, args.resourceId);
  if (!storageAvailable()) return { ok: false, key, reason: "storage_unavailable" };
  const now = args.now ?? new Date();
  const ttlMs = Math.max(60_000, args.ttlMs ?? DEFAULT_DRAFT_TTL_MS);
  const envelope: FormDraftEnvelope<T> = {
    version: FORM_DRAFT_VERSION,
    formKey: args.formKey,
    userScope: args.userScope || "anon",
    resourceId: args.resourceId ?? null,
    baseVersion: args.baseVersion ?? null,
    savedAt: now.toISOString(),
    expiresAt: new Date(now.getTime() + ttlMs).toISOString(),
    data: args.data,
    checksum: checksum(args.data),
  };
  const serialized = JSON.stringify(envelope);
  if (serialized.length > MAX_DRAFT_BYTES) {
    return { ok: false, key, reason: "draft_too_large" };
  }
  try {
    window.localStorage.setItem(key, serialized);
    return { ok: true, key };
  } catch (e) {
    return { ok: false, key, reason: "storage_write_failed" };
  }
}

export function loadFormDraft<T>(args: {
  formKey: string;
  userScope: string;
  resourceId?: string | null;
  now?: Date;
}): DraftLoadResult<T> {
  const key = draftStorageKey(args.formKey, args.userScope, args.resourceId);
  if (!storageAvailable()) return { status: "missing" };
  let raw: string | null = null;
  try {
    raw = window.localStorage.getItem(key);
  } catch {
    return { status: "missing" };
  }
  if (!raw) return { status: "missing" };
  try {
    const parsed = JSON.parse(raw) as FormDraftEnvelope<T>;
    if (
      !parsed ||
      parsed.version !== FORM_DRAFT_VERSION ||
      parsed.formKey !== args.formKey ||
      parsed.userScope !== (args.userScope || "anon") ||
      (parsed.resourceId ?? null) !== (args.resourceId ?? null) ||
      typeof parsed.savedAt !== "string" ||
      typeof parsed.expiresAt !== "string"
    ) {
      window.localStorage.removeItem(key);
      return { status: "invalid" };
    }
    const now = args.now ?? new Date();
    if (Date.parse(parsed.expiresAt) <= now.getTime()) {
      window.localStorage.removeItem(key);
      return { status: "expired" };
    }
    if (checksum(parsed.data) !== parsed.checksum) {
      window.localStorage.removeItem(key);
      return { status: "invalid" };
    }
    return { status: "ok", draft: parsed };
  } catch {
    try { window.localStorage.removeItem(key); } catch { /* noop */ }
    return { status: "invalid" };
  }
}

export function clearFormDraft(args: {
  formKey: string;
  userScope: string;
  resourceId?: string | null;
}): void {
  if (!storageAvailable()) return;
  try {
    window.localStorage.removeItem(draftStorageKey(args.formKey, args.userScope, args.resourceId));
  } catch {
    // noop
  }
}

export function detectDraftConflict<T>(args: {
  draft: FormDraftEnvelope<T>;
  serverVersion: string | null;
  serverData: T;
}): DraftConflict<T> {
  const draftBaseVersion = args.draft.baseVersion ?? null;
  const serverVersion = args.serverVersion ?? null;
  const localData = args.draft.data;
  const serverData = args.serverData;

  const sameData = stableStringify(localData) === stableStringify(serverData);
  if (sameData) {
    return { reason: "none", serverVersion, draftBaseVersion, serverData, localData };
  }
  if (!draftBaseVersion || !serverVersion) {
    return { reason: "missing_base_version", serverVersion, draftBaseVersion, serverData, localData };
  }
  if (draftBaseVersion === serverVersion) {
    return { reason: "local_newer", serverVersion, draftBaseVersion, serverData, localData };
  }
  // Different base versions and different data: server changed since draft was taken.
  return { reason: "server_newer", serverVersion, draftBaseVersion, serverData, localData };
}

export function redactDraftFields<T extends Record<string, unknown>>(
  data: T,
  sensitiveKeys: string[],
): Partial<T> {
  const out: Partial<T> = { ...data };
  for (const k of sensitiveKeys) {
    if (k in out) {
      delete out[k as keyof T];
    }
  }
  return out;
}

export function purgeExpiredDrafts(now: Date = new Date()): number {
  if (!storageAvailable()) return 0;
  let removed = 0;
  try {
    const keys: string[] = [];
    for (let i = 0; i < window.localStorage.length; i++) {
      const k = window.localStorage.key(i);
      if (k && k.startsWith("arenax:draft:v1:")) keys.push(k);
    }
    for (const k of keys) {
      const raw = window.localStorage.getItem(k);
      if (!raw) continue;
      try {
        const parsed = JSON.parse(raw) as { expiresAt?: string };
        if (!parsed.expiresAt || Date.parse(parsed.expiresAt) <= now.getTime()) {
          window.localStorage.removeItem(k);
          removed++;
        }
      } catch {
        window.localStorage.removeItem(k);
        removed++;
      }
    }
  } catch {
    // noop
  }
  return removed;
}
