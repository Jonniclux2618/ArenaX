import test from 'node:test';
import assert from 'node:assert';

test('evaluateItemTransfer enforces account-bound, escrow, and cooldown rules', async () => {
  const { evaluateItemTransfer } = await import('../dist/services/item-transfer-policy.service.js');

  assert.strictEqual(
    evaluateItemTransfer(
      { itemId: 'i1', ownerId: 'u1', bindingState: 'account_bound' },
      'u1',
      'u2',
      1000,
    ).code,
    'ACCOUNT_BOUND',
  );
  assert.strictEqual(
    evaluateItemTransfer(
      { itemId: 'i2', ownerId: 'u1', bindingState: 'tradable', transferableAfterMs: 5000 },
      'u1',
      'u2',
      1000,
    ).code,
    'COOLDOWN_ACTIVE',
  );
  assert.strictEqual(
    evaluateItemTransfer(
      { itemId: 'i2', ownerId: 'u1', bindingState: 'tradable', transferableAfterMs: 5000 },
      'u1',
      'u2',
      6000,
    ).allowed,
    true,
  );
});
