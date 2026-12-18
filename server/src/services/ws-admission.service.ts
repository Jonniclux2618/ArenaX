export interface WsAdmissionLimits {
  maxPerAccount: number;
  maxPerRegion: number;
  maxGlobal: number;
}

export interface WsAdmissionDecision {
  admitted: boolean;
  code: 'OK' | 'GLOBAL_LIMIT_REACHED' | 'REGION_LIMIT_REACHED' | 'ACCOUNT_LIMIT_REACHED';
}

export class WebSocketAdmissionController {
  private readonly connections = new Map<string, { accountId: string; region: string }>();
  private readonly accountCounts = new Map<string, number>();
  private readonly regionCounts = new Map<string, number>();

  constructor(private readonly limits: WsAdmissionLimits) {}

  admit(connectionId: string, accountId: string, region: string): WsAdmissionDecision {
    if (this.connections.has(connectionId)) {
      return { admitted: true, code: 'OK' };
    }
    if (this.connections.size >= this.limits.maxGlobal) {
      return { admitted: false, code: 'GLOBAL_LIMIT_REACHED' };
    }
    if ((this.regionCounts.get(region) ?? 0) >= this.limits.maxPerRegion) {
      return { admitted: false, code: 'REGION_LIMIT_REACHED' };
    }
    if ((this.accountCounts.get(accountId) ?? 0) >= this.limits.maxPerAccount) {
      return { admitted: false, code: 'ACCOUNT_LIMIT_REACHED' };
    }

    this.connections.set(connectionId, { accountId, region });
    this.accountCounts.set(accountId, (this.accountCounts.get(accountId) ?? 0) + 1);
    this.regionCounts.set(region, (this.regionCounts.get(region) ?? 0) + 1);
    return { admitted: true, code: 'OK' };
  }

  release(connectionId: string): boolean {
    const info = this.connections.get(connectionId);
    if (!info) return false;
    this.connections.delete(connectionId);
    this.accountCounts.set(info.accountId, Math.max(0, (this.accountCounts.get(info.accountId) ?? 1) - 1));
    this.regionCounts.set(info.region, Math.max(0, (this.regionCounts.get(info.region) ?? 1) - 1));
    return true;
  }

  get activeCount(): number {
    return this.connections.size;
  }
}
