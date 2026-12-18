import test from 'node:test';
import assert from 'node:assert';

test('computeRoyaltySplit preserves exact conservation and enforces bounds', async () => {
  const { computeRoyaltySplit } = await import('../dist/services/creator-royalty.service.js');
  const split = computeRoyaltySplit({
    grossAmount: 100_000n,
    royaltyBps: 500n,
    platformFeeBps: 250n,
  });

  assert.strictEqual(split.creatorRoyalty, 5_000n);
  assert.strictEqual(split.platformFee, 2_500n);
  assert.strictEqual(split.sellerProceeds, 92_500n);
  assert.strictEqual(split.creatorRoyalty + split.platformFee + split.sellerProceeds, split.grossAmount);

  assert.throws(() =>
    computeRoyaltySplit({ grossAmount: 1_000n, royaltyBps: 3_000n, platformFeeBps: 100n }),
  );
  assert.throws(() =>
    computeRoyaltySplit({ grossAmount: -1n, royaltyBps: 100n, platformFeeBps: 100n }),
  );
});
