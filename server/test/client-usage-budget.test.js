import test from 'node:test';
import assert from 'node:assert';

test('ClientUsageBudgetTracker attributes usage per endpoint and enforces budget caps', async () => {
  const { ClientUsageBudgetTracker } = await import('../dist/services/client-usage-budget.service.js');
  const tracker = new ClientUsageBudgetTracker();
  tracker.setClientLimit('client-a', 10);

  assert.strictEqual(tracker.consume('client-a', '/v1/matches', 4).allowed, true);
  assert.strictEqual(tracker.consume('client-a', '/v1/tournaments', 6).remainingUnits, 0);
  assert.strictEqual(tracker.consume('client-a', '/v1/matches', 1).allowed, false);
  assert.deepStrictEqual(tracker.getEndpointAttribution('client-a'), {
    '/v1/matches': 4,
    '/v1/tournaments': 6,
  });
});
