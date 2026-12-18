import test from 'node:test';
import assert from 'node:assert';

test('createWorkerIdentity enforces least-privilege scopes and denies admin/wildcard access', async () => {
  const { authorizeWorkerScope, createWorkerIdentity } = await import(
    '../dist/services/worker-identity.service.js'
  );
  const dispatcher = createWorkerIdentity('worker-webhook-01', 'webhook_dispatcher');

  assert.strictEqual(authorizeWorkerScope(dispatcher, 'webhook:deliver'), true);
  assert.strictEqual(authorizeWorkerScope(dispatcher, 'payout:reconcile'), false);
  assert.strictEqual(authorizeWorkerScope(dispatcher, 'admin:root'), false);
  assert.strictEqual(authorizeWorkerScope(dispatcher, '*'), false);
});
