export interface ClientBudgetCheck {
  allowed: boolean;
  usedUnits: number;
  limitUnits: number;
  remainingUnits: number;
}

export class ClientUsageBudgetTracker {
  private readonly limits = new Map<string, number>();
  private readonly usage = new Map<string, number>();
  private readonly byEndpoint = new Map<string, Map<string, number>>();

  setClientLimit(clientId: string, limitUnits: number): void {
    if (limitUnits < 0) throw new Error('limitUnits must be non-negative');
    this.limits.set(clientId, limitUnits);
  }

  consume(clientId: string, endpoint: string, costUnits = 1): ClientBudgetCheck {
    if (costUnits <= 0) throw new Error('costUnits must be positive');
    const limitUnits = this.limits.get(clientId) ?? Number.POSITIVE_INFINITY;
    const current = this.usage.get(clientId) ?? 0;

    if (current + costUnits > limitUnits) {
      return {
        allowed: false,
        usedUnits: current,
        limitUnits,
        remainingUnits: Math.max(0, limitUnits - current),
      };
    }

    const updated = current + costUnits;
    this.usage.set(clientId, updated);
    let endpointMap = this.byEndpoint.get(clientId);
    if (!endpointMap) {
      endpointMap = new Map<string, number>();
      this.byEndpoint.set(clientId, endpointMap);
    }
    endpointMap.set(endpoint, (endpointMap.get(endpoint) ?? 0) + costUnits);

    return {
      allowed: true,
      usedUnits: updated,
      limitUnits,
      remainingUnits: Number.isFinite(limitUnits) ? limitUnits - updated : Number.POSITIVE_INFINITY,
    };
  }

  getEndpointAttribution(clientId: string): Record<string, number> {
    const map = this.byEndpoint.get(clientId);
    return map ? Object.fromEntries(map.entries()) : {};
  }
}
