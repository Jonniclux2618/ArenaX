export interface CampaignRewardClaim {
  accountId: string;
  campaignId: string;
  rewardGroupKey: string;
}

export interface RewardClaimResult {
  granted: boolean;
  dedupKey: string;
  existingCampaignId?: string;
}

export class CampaignRewardDedupLedger {
  private readonly grantedByKey = new Map<string, string>();

  static buildDedupKey(accountId: string, rewardGroupKey: string): string {
    return `${accountId.trim()}::${rewardGroupKey.trim()}`;
  }

  claim(request: CampaignRewardClaim): RewardClaimResult {
    const dedupKey = CampaignRewardDedupLedger.buildDedupKey(
      request.accountId,
      request.rewardGroupKey,
    );
    const existingCampaignId = this.grantedByKey.get(dedupKey);
    if (existingCampaignId !== undefined) {
      return { granted: false, dedupKey, existingCampaignId };
    }
    this.grantedByKey.set(dedupKey, request.campaignId);
    return { granted: true, dedupKey };
  }

  hasClaimed(accountId: string, rewardGroupKey: string): boolean {
    return this.grantedByKey.has(
      CampaignRewardDedupLedger.buildDedupKey(accountId, rewardGroupKey),
    );
  }
}
