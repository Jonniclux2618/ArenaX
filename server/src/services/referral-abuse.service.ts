export interface ReferralEvaluationInput {
  referrerId: string;
  inviteeId: string;
  referrerDeviceHash: string;
  inviteeDeviceHash: string;
  referrerCompletedCount: number;
  maxRewardsPerReferrer: number;
  inviteeAlreadyClaimed: boolean;
}

export interface ReferralEvaluationResult {
  allowed: boolean;
  code:
    | 'OK'
    | 'SELF_REFERRAL'
    | 'DEVICE_COLLISION'
    | 'INVITEE_ALREADY_CLAIMED'
    | 'REFERRER_CAP_EXCEEDED';
}

export function evaluateReferralReward(input: ReferralEvaluationInput): ReferralEvaluationResult {
  if (input.referrerId === input.inviteeId) {
    return { allowed: false, code: 'SELF_REFERRAL' };
  }
  if (
    input.referrerDeviceHash.trim() !== '' &&
    input.referrerDeviceHash === input.inviteeDeviceHash
  ) {
    return { allowed: false, code: 'DEVICE_COLLISION' };
  }
  if (input.inviteeAlreadyClaimed) {
    return { allowed: false, code: 'INVITEE_ALREADY_CLAIMED' };
  }
  if (input.referrerCompletedCount >= input.maxRewardsPerReferrer) {
    return { allowed: false, code: 'REFERRER_CAP_EXCEEDED' };
  }
  return { allowed: true, code: 'OK' };
}
