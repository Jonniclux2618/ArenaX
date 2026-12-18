export interface ConsentGrant {
  userId: string;
  clientId: string;
  scopes: ReadonlySet<string>;
  grantedAtMs: number;
  expiresAtMs?: number;
}

export class ClientConsentRegistry {
  private readonly grants = new Map<string, ConsentGrant>();

  private key(userId: string, clientId: string): string {
    return `${userId}::${clientId}`;
  }

  grant(
    userId: string,
    clientId: string,
    scopes: readonly string[],
    nowMs = Date.now(),
    expiresAtMs?: number,
  ): ConsentGrant {
    const cleaned = new Set(scopes.map((s) => s.trim()).filter(Boolean));
    if (cleaned.size === 0) {
      throw new Error('At least one consent scope must be specified');
    }
    const grant: ConsentGrant = {
      userId,
      clientId,
      scopes: cleaned,
      grantedAtMs: nowMs,
      expiresAtMs,
    };
    this.grants.set(this.key(userId, clientId), grant);
    return grant;
  }

  revokeScopes(userId: string, clientId: string, scopesToRemove?: readonly string[]): boolean {
    const k = this.key(userId, clientId);
    const existing = this.grants.get(k);
    if (!existing) return false;
    if (!scopesToRemove) {
      this.grants.delete(k);
      return true;
    }
    const remaining = new Set(existing.scopes);
    for (const scope of scopesToRemove) {
      remaining.delete(scope);
    }
    if (remaining.size === 0) {
      this.grants.delete(k);
    } else {
      this.grants.set(k, { ...existing, scopes: remaining });
    }
    return true;
  }

  hasScopes(
    userId: string,
    clientId: string,
    requiredScopes: readonly string[],
    nowMs = Date.now(),
  ): boolean {
    const grant = this.grants.get(this.key(userId, clientId));
    if (!grant) return false;
    if (grant.expiresAtMs !== undefined && nowMs >= grant.expiresAtMs) {
      return false;
    }
    return requiredScopes.every((scope) => grant.scopes.has(scope));
  }
}
