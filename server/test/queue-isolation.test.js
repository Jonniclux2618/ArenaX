import test from 'node:test';
import assert from 'node:assert';

test('FairIsolatedQueue prioritizes critical lanes and caps per-tenant depth', async () => {
  const { FairIsolatedQueue } = await import('../dist/services/queue-isolation.service.js');
  const queue = new FairIsolatedQueue(2);

  assert.strictEqual(queue.enqueue({ id: 'j1', tenantId: 't1', criticality: 'bulk', payload: {} }), true);
  assert.strictEqual(queue.enqueue({ id: 'j2', tenantId: 't1', criticality: 'standard', payload: {} }), true);
  assert.strictEqual(queue.enqueue({ id: 'j3', tenantId: 't1', criticality: 'bulk', payload: {} }), false);
  assert.strictEqual(queue.enqueue({ id: 'j4', tenantId: 't2', criticality: 'critical', payload: {} }), true);

  assert.strictEqual(queue.dequeueNext()?.id, 'j4');
  assert.strictEqual(queue.dequeueNext()?.id, 'j2');
  assert.strictEqual(queue.dequeueNext()?.id, 'j1');
  assert.strictEqual(queue.dequeueNext(), undefined);
});
