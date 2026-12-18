import test from 'node:test';
import assert from 'node:assert';

test('CampaignRewardDedupLedger prevents duplicate rewards across overlapping campaigns', async () => {
  const { CampaignRewardDedupLedger } = await import('../dist/services/campaign-dedup.service.js');
  const ledger = new CampaignRewardDedupLedger();

  const first = ledger.claim({
    accountId: 'player-1',
    campaignId: 'season-1-launch',
    rewardGroupKey: 'welcome-badge',
  });
  assert.strictEqual(first.granted, true);

  const duplicate = ledger.claim({
    accountId: 'player-1',
    campaignId: 'season-1-partner-promo',
    rewardGroupKey: 'welcome-badge',
  });
  assert.strictEqual(duplicate.granted, false);
  assert.strictEqual(duplicate.existingCampaignId, 'season-1-launch');

  const distinct = ledger.claim({
    accountId: 'player-1',
    campaignId: 'season-1-partner-promo',
    rewardGroupKey: 'partner-skin',
  });
  assert.strictEqual(distinct.granted, true);
});
