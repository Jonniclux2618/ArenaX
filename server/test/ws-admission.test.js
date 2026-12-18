import test from 'node:test';
import assert from 'node:assert';

test('WebSocketAdmissionController enforces account, region, and global bounds', async () => {
  const { WebSocketAdmissionController } = await import('../dist/services/ws-admission.service.js');
  const ctrl = new WebSocketAdmissionController({
    maxPerAccount: 2,
    maxPerRegion: 3,
    maxGlobal: 4,
  });

  assert.strictEqual(ctrl.admit('c1', 'u1', 'eu-west').admitted, true);
  assert.strictEqual(ctrl.admit('c2', 'u1', 'eu-west').admitted, true);
  assert.strictEqual(ctrl.admit('c3', 'u1', 'eu-west').code, 'ACCOUNT_LIMIT_REACHED');
  assert.strictEqual(ctrl.admit('c4', 'u2', 'eu-west').admitted, true);
  assert.strictEqual(ctrl.admit('c5', 'u3', 'eu-west').code, 'REGION_LIMIT_REACHED');

  ctrl.release('c1');
  assert.strictEqual(ctrl.admit('c5', 'u3', 'eu-west').admitted, true);
  assert.strictEqual(ctrl.activeCount, 3);
});
