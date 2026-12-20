const test = require('node:test');
const assert = require('node:assert/strict');
const { ClubRole } = require('@prisma/client');
const {
  ClubService,
  canManageClubRole,
  createClubSlug,
} = require('../dist/services/club.service.js');

test('club permission bundles keep owner, admin, moderator, and member scopes distinct', () => {
  assert.equal(canManageClubRole(ClubRole.OWNER, 'ROLES_MANAGE'), true);
  assert.equal(canManageClubRole(ClubRole.ADMIN, 'APPLICATIONS_DECIDE'), true);
  assert.equal(canManageClubRole(ClubRole.MODERATOR, 'APPLICATIONS_READ'), true);
  assert.equal(canManageClubRole(ClubRole.MODERATOR, 'ROLES_MANAGE'), false);
  assert.equal(canManageClubRole(ClubRole.MEMBER, 'APPLICATIONS_READ'), false);
});

test('club slugs are URL-safe and preserve a readable name prefix', () => {
  const slug = createClubSlug('Élite Team / North');
  assert.match(slug, /^elite-team-north-[a-f0-9]{8}$/);
});

test('public club listings apply filters and return only privacy-safe fields', async () => {
  let query;
  const db = {
    club: {
      findMany: async (args) => {
        query = args;
        return [{
          id: 'club-1',
          slug: 'club-one',
          name: 'Club One',
          description: 'Public club',
          gameId: 'game-1',
          isRecruiting: true,
          minRating: 10,
          maxRating: 100,
          maxMembers: 20,
          owner: { username: 'owner' },
          _count: { memberships: 3 },
        }];
      },
    },
  };
  const clubs = await new ClubService(db).listPublicClubs({
    search: 'club',
    gameId: 'game-1',
    recruitingOnly: true,
    rating: 50,
    limit: 10,
  });

  assert.equal(query.where.status, 'ACTIVE');
  assert.equal(query.where.visibility, 'PUBLIC');
  assert.equal(query.where.gameId, 'game-1');
  assert.equal(query.where.isRecruiting, true);
  assert.equal(query.take, 10);
  assert.equal(clubs[0].memberCount, 3);
  assert.equal('email' in clubs[0].owner, false);
  assert.equal('memberships' in clubs[0], false);
});

test('repeated membership applications return the existing pending application', async () => {
  const pending = { id: 'application-1', status: 'PENDING' };
  let memberCountRead = false;
  const tx = {
    club: {
      findFirst: async () => ({ id: 'club-1', isRecruiting: true, maxMembers: 20 }),
    },
    clubMembership: {
      findUnique: async () => pending,
      count: async () => {
        memberCountRead = true;
        return 2;
      },
    },
  };
  const db = { $transaction: (callback) => callback(tx) };

  const result = await new ClubService(db).applyToClub('club-1', 'user-1');

  assert.deepStrictEqual(result, pending);
  assert.equal(memberCountRead, false);
});

test('club admins cannot grant admin roles or manage another admin', async () => {
  const tx = {
    club: {
      findUnique: async () => ({
        ownerId: 'owner',
        memberships: [{ role: ClubRole.ADMIN }],
      }),
    },
    clubMembership: {
      findFirst: async () => ({ id: 'target-membership', role: ClubRole.ADMIN }),
    },
  };
  const service = new ClubService({ $transaction: (callback) => callback(tx) });

  await assert.rejects(
    service.changeMemberRole('admin', 'club-1', 'another-admin', ClubRole.MEMBER),
    (error) => error.status === 403,
  );
  await assert.rejects(
    service.changeMemberRole('admin', 'club-1', 'member', ClubRole.ADMIN),
    (error) => error.status === 403,
  );
});

test('active club members can leave, but the owner must transfer ownership first', async () => {
  const audits = [];
  const tx = {
    club: {
      findUnique: async () => ({ ownerId: 'owner' }),
    },
    clubMembership: {
      findUnique: async ({ where }) => ({
        id: 'membership-1',
        role: where.clubId_userId.userId === 'owner' ? ClubRole.OWNER : ClubRole.MEMBER,
        status: 'ACTIVE',
      }),
      update: async ({ data }) => ({ id: 'membership-1', status: data.status }),
    },
    clubAuditEvent: {
      create: async ({ data }) => audits.push(data),
    },
  };
  const service = new ClubService({ $transaction: (callback) => callback(tx) });

  const result = await service.leaveClub('club-1', 'member-1');
  assert.deepStrictEqual(result, { id: 'membership-1', status: 'REMOVED' });
  assert.equal(audits[0].action, 'membership.left');
  await assert.rejects(
    service.leaveClub('club-1', 'owner'),
    (error) => error.status === 409,
  );
});

test('only the current owner can request an ownership transfer', async () => {
  const service = new ClubService({
    $transaction: (callback) =>
      callback({
        club: {
          findUnique: async () => ({ ownerId: 'owner' }),
        },
      }),
  });

  await assert.rejects(
    service.transferOwnership('member', 'club-1', 'owner'),
    (error) => error.status === 403,
  );
});

test('club creation replays an idempotency key and rejects changed request data', async () => {
  const state = { club: null, membershipCreates: 0, auditCreates: 0, clubCreates: 0 };
  const clubModel = {
    findUnique: async ({ select }) =>
      state.club && Object.fromEntries(
        Object.keys(select).filter((field) => select[field]).map((field) => [field, state.club[field]]),
      ),
    create: async ({ data, select }) => {
      state.clubCreates += 1;
      state.club = { id: 'club-1', ...data };
      return Object.fromEntries(
        Object.keys(select).filter((field) => select[field]).map((field) => [field, state.club[field]]),
      );
    },
  };
  const tx = {
    club: clubModel,
    clubMembership: {
      create: async () => {
        state.membershipCreates += 1;
      },
    },
    clubAuditEvent: {
      create: async () => {
        state.auditCreates += 1;
      },
    },
  };
  const service = new ClubService({
    club: clubModel,
    $transaction: (callback) => callback(tx),
  });
  const input = {
    name: 'Test Club',
    description: 'A club for testing',
    gameId: 'game-1',
  };

  const original = await service.createClub('owner-1', input, { idempotencyKey: 'create-key-1' });
  const replay = await service.createClub('owner-1', input, { idempotencyKey: 'create-key-1' });

  assert.equal(replay.id, original.id);
  assert.equal('createRequestKey' in original, false);
  assert.equal('createRequestHash' in original, false);
  assert.equal(state.clubCreates, 1);
  assert.equal(state.membershipCreates, 1);
  assert.equal(state.auditCreates, 1);
  await assert.rejects(
    service.createClub(
      'owner-1',
      { ...input, description: 'A changed request body' },
      { idempotencyKey: 'create-key-1' },
    ),
    (error) => error.status === 409,
  );
});
