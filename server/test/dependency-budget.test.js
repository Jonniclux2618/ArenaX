import test from 'node:test';
import assert from 'node:assert';

test('allocateDependencyBudget clamps timeouts and rejects exhausted budgets', async () => {
  const { allocateDependencyBudget } = await import('../dist/services/dependency-budget.service.js');
  const policy = {
    dependency: 'soroban-rpc',
    defaultTimeoutMs: 1_500,
    maxTimeoutMs: 3_000,
    minViableBudgetMs: 250,
    maxRetries: 2,
  };

  const ok = allocateDependencyBudget(policy, 4_000, 1_500);
  assert.strictEqual(ok.allowed, true);
  assert.strictEqual(ok.effectiveTimeoutMs, 1_500);
  assert.strictEqual(ok.allowedRetries, 1);

  const tight = allocateDependencyBudget(policy, 600, 1_500);
  assert.strictEqual(tight.allowed, true);
  assert.strictEqual(tight.effectiveTimeoutMs, 600);
  assert.strictEqual(tight.allowedRetries, 0);

  const denied = allocateDependencyBudget(policy, 100);
  assert.strictEqual(denied.allowed, false);
  assert.strictEqual(denied.effectiveTimeoutMs, 0);
});
