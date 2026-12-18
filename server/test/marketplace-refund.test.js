import test from 'node:test';
import assert from 'node:assert';

test('evaluateMarketplaceRefund enforces idempotency, window limits, and audit records', async () => {
  const { evaluateMarketplaceRefund } = await import('../dist/services/marketplace-refund.service.js');
  const order = {
    orderId: 'ord-1',
    buyerId: 'buyer-1',
    amount: 5000n,
    settledAtMs: 1_000,
    refunded: false,
  };

  const approved = evaluateMarketplaceRefund({
    order,
    actorId: 'admin-1',
    reasonCode: 'DELIVERY_FAILED',
    maxRefundWindowMs: 10_000,
    nowMs: 5_000,
  });
  assert.strictEqual(approved.approved, true);
  assert.strictEqual(approved.auditRecord?.refundedAmount, 5000n);

  const expired = evaluateMarketplaceRefund({
    order,
    actorId: 'admin-1',
    reasonCode: 'DELIVERY_FAILED',
    maxRefundWindowMs: 1_000,
    nowMs: 5_000,
  });
  assert.strictEqual(expired.code, 'WINDOW_EXPIRED');

  const already = evaluateMarketplaceRefund({
    order: { ...order, refunded: true },
    actorId: 'admin-1',
    reasonCode: 'FRAUD_REVERSAL',
    maxRefundWindowMs: 1_000,
    nowMs: 5_000,
  });
  assert.strictEqual(already.code, 'ALREADY_REFUNDED');
});
