import test from 'node:test';
import assert from 'node:assert';

test('evaluateReferralReward blocks self-referrals, shared devices, and cap breaches', async () => {
  const { evaluateReferralReward } = await import('../dist/services/referral-abuse.service.js');
  const base = {
    referrerId: 'u1',
    inviteeId: 'u2',
    referrerDeviceHash: 'dev-a',
    inviteeDeviceHash: 'dev-b',
    referrerCompletedCount: 2,
    maxRewardsPerReferrer: 10,
    inviteeAlreadyClaimed: false,
  };

  assert.strictEqual(evaluateReferralReward(base).allowed, true);
  assert.strictEqual(evaluateReferralReward({ ...base, inviteeId: 'u1' }).code, 'SELF_REFERRAL');
  assert.strictEqual(evaluateReferralReward({ ...base, inviteeDeviceHash: 'dev-a' }).code, 'DEVICE_COLLISION');
  assert.strictEqual(evaluateReferralReward({ ...base, inviteeAlreadyClaimed: true }).code, 'INVITEE_ALREADY_CLAIMED');
  assert.strictEqual(evaluateReferralReward({ ...base, referrerCompletedCount: 10 }).code, 'REFERRER_CAP_EXCEEDED');
});
