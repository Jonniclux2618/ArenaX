import test from 'node:test'
import assert from 'node:assert/strict'

const loadService = async () => {
  const [{ ClubService, getClubOnboardingChecklist }, { notificationService }] =
    await Promise.all([
      import('../dist/services/club.service.js'),
      import('../dist/services/notification.service.js'),
    ])
  return { ClubService, getClubOnboardingChecklist, notificationService }
}

test('onboarding keeps profile and rules optional while requiring safety review to publish', async () => {
  const { getClubOnboardingChecklist } = await loadService()
  const checklist = getClubOnboardingChecklist({
    name: 'Arena Club',
    description: null,
    rules: null,
    safetySettings: { visibility: 'INVITE_ONLY', requireApproval: true },
    onboardingProgress: { profile: false, rules: false, safety: true },
  })

  assert.equal(checklist.canPublish, true)
  assert.deepEqual(
    checklist.steps.map(({ key, requiredToPublish }) => [key, requiredToPublish]),
    [['profile', false], ['rules', false], ['safety', true]],
  )

  const incomplete = getClubOnboardingChecklist({
    name: 'Arena Club',
    description: null,
    rules: null,
    safetySettings: {},
    onboardingProgress: { profile: true, rules: true, safety: false },
  })
  assert.equal(incomplete.canPublish, false)
})

test('invitation tokens are hashed at rest and repeated redemption does not consume another use', async () => {
  const { ClubService } = await loadService()
  const club = {
    id: 'club-1',
    name: 'Arena Club',
    slug: 'arena-club-1',
    description: null,
    rules: null,
    safetySettings: { visibility: 'INVITE_ONLY', requireApproval: true },
    onboardingProgress: { profile: false, rules: false, safety: false },
    ownerId: 'owner-1',
    ownerLastActivityAt: new Date('2026-12-20T00:00:00Z'),
    publishedAt: null,
  }
  const members = new Map([
    ['club-1:owner-1', { clubId: 'club-1', userId: 'owner-1', role: 'OWNER', status: 'ACTIVE' }],
  ])
  const redemptions = new Set()
  const audits = []
  let link
  const now = new Date('2026-12-20T00:00:00Z')
  const db = {
    $transaction: async (operation) => operation(db),
    $queryRaw: async () => [],
    club: {
      findUnique: async () => club,
      update: async ({ data }) => Object.assign(club, data),
    },
    clubMembership: {
      findUnique: async ({ where }) => members.get(`${where.clubId_userId.clubId}:${where.clubId_userId.userId}`) ?? null,
      create: async ({ data }) => {
        const row = { ...data, id: `member-${data.userId}`, createdAt: now }
        members.set(`${data.clubId}:${data.userId}`, row)
        return row
      },
      update: async ({ where, data }) => {
        const row = members.get(`${where.clubId_userId.clubId}:${where.clubId_userId.userId}`)
        Object.assign(row, data)
        return row
      },
    },
    tournament: { findUnique: async () => null },
    invitationLink: {
      create: async ({ data }) => {
        link = { id: 'link-1', ...data, uses: 0, revokedAt: null }
        return link
      },
      findUnique: async ({ where }) => where.tokenHash === link?.tokenHash
        ? {
            ...link,
            club: {
              id: club.id,
              name: club.name,
              slug: club.slug,
              safetySettings: club.safetySettings,
            },
            tournament: null,
          }
        : null,
      updateMany: async ({ where, data }) => {
        if (
          link.id !== where.id ||
          link.revokedAt !== null ||
          link.expiresAt <= where.expiresAt.gt ||
          link.uses >= link.maxUses
        ) return { count: 0 }
        link.uses += data.uses.increment
        return { count: 1 }
      },
    },
    invitationRedemption: {
      findUnique: async ({ where }) => redemptions.has(`${where.invitationId_userId.invitationId}:${where.invitationId_userId.userId}`)
        ? { invitationId: link.id, userId: where.invitationId_userId.userId }
        : null,
      create: async ({ data }) => {
        redemptions.add(`${data.invitationId}:${data.userId}`)
        return data
      },
    },
    clubAuditEvent: {
      create: async ({ data }) => {
        audits.push(data)
        return data
      },
    },
  }
  const service = new ClubService(db, () => now)

  const invitation = await service.createInvitationLink('owner-1', 'CLUB', club.id, {
    expiresInHours: 24,
    maxUses: 1,
  })
  assert.equal(link.tokenHash.length, 64)
  assert.notEqual(link.tokenHash, invitation.token)
  assert.equal(JSON.stringify(link).includes(invitation.token), false)

  const accepted = await service.acceptInvitation(invitation.token, 'member-1')
  assert.equal(accepted.pendingApproval, true)
  assert.equal(members.get('club-1:member-1').status, 'PENDING')
  assert.equal(link.uses, 1)

  const retried = await service.acceptInvitation(invitation.token, 'member-1')
  assert.equal(retried.pendingApproval, true)
  assert.equal(link.uses, 1)
  assert.equal(redemptions.size, 1)
  assert.equal(audits.some((event) => event.eventType === 'MEMBER_JOINED'), true)

  members.get('club-1:member-1').status = 'LEFT'
  await assert.rejects(
    service.acceptInvitation(invitation.token, 'member-1'),
    /already been redeemed/,
  )
  assert.equal(link.uses, 1)
})

test('club reports suppress cohorts smaller than five and expose no member identifiers', async () => {
  const { ClubService } = await loadService()
  const db = {
    club: { findUnique: async () => ({ id: 'club-1', ownerId: 'owner-1' }) },
    clubMembership: {
      findUnique: async () => ({ role: 'OWNER', status: 'ACTIVE' }),
    },
    $queryRaw: async () => [{
      participatingMembers: 4n,
      finalizedMatches: 12n,
      participations: 16n,
      wins: 9n,
      losses: 7n,
      draws: 0n,
    }],
  }
  const report = await new ClubService(db).getParticipationReport('club-1', 'owner-1', 30)

  assert.deepEqual(report, {
    suppressed: true,
    reason: 'MINIMUM_COHORT_NOT_MET',
    minimumCohortSize: 5,
    periodDays: 30,
  })
  assert.equal(JSON.stringify(report).includes('player'), false)
})

test('contested recovery transfers ownership only after two distinct active member approvals', async () => {
  const { ClubService } = await loadService()
  const now = new Date('2026-12-20T00:00:00Z')
  const club = {
    id: 'club-1',
    ownerId: 'owner-1',
    ownerLastActivityAt: new Date(now.getTime() - 100 * 24 * 60 * 60 * 1000),
  }
  const request = {
    id: 'recovery-1',
    clubId: club.id,
    requestedById: 'claimant-1',
    status: 'PENDING',
    contested: true,
    ownerActivityAt: club.ownerLastActivityAt,
    coolingUntil: new Date(now.getTime() - 1),
  }
  const memberships = new Map([
    ['owner-1', { userId: 'owner-1', role: 'OWNER', status: 'ACTIVE' }],
    ['claimant-1', { userId: 'claimant-1', role: 'MEMBER', status: 'ACTIVE' }],
    ['reviewer-1', { userId: 'reviewer-1', role: 'MEMBER', status: 'ACTIVE' }],
    ['reviewer-2', { userId: 'reviewer-2', role: 'MEMBER', status: 'ACTIVE' }],
  ])
  const reviews = new Map()
  const audits = []
  const db = {
    $transaction: async (operation) => operation(db),
    $queryRaw: async () => [],
    club: {
      findUnique: async () => club,
      update: async ({ data }) => Object.assign(club, data),
    },
    user: { findUnique: async () => ({ deletedAt: null }) },
    clubMembership: {
      findUnique: async ({ where }) => memberships.get(where.clubId_userId.userId) ?? null,
      findMany: async ({ where }) => [...memberships.values()].filter((member) =>
        member.status === where.status &&
        where.userId.in.includes(member.userId),
      ),
      updateMany: async ({ where, data }) => {
        let count = 0
        for (const member of memberships.values()) {
          if (member.userId === where.clubId_userId?.userId || member.role === where.role) {
            Object.assign(member, data)
            count++
          }
        }
        return { count }
      },
      update: async ({ where, data }) => {
        const row = memberships.get(where.clubId_userId.userId)
        Object.assign(row, data)
        return row
      },
    },
    clubRecoveryRequest: {
      findFirst: async () => request.status === 'PENDING' ? request : null,
      update: async ({ data }) => Object.assign(request, data),
      findMany: async () => [],
      updateMany: async () => ({ count: 0 }),
    },
    clubRecoveryReview: {
      findUnique: async ({ where }) => reviews.get(where.requestId_reviewerId.reviewerId) ?? null,
      create: async ({ data }) => {
        reviews.set(data.reviewerId, data)
        return data
      },
      findMany: async ({ where }) => [...reviews.values()].filter(
        (review) => review.decision === where.decision &&
          !where.reviewerId.notIn.includes(review.reviewerId),
      ).map(({ reviewerId }) => ({ reviewerId })),
    },
    clubAuditEvent: {
      create: async ({ data }) => {
        audits.push(data)
        return data
      },
    },
  }
  const service = new ClubService(db, () => now)

  const firstReview = await service.reviewRecovery(club.id, request.id, 'reviewer-1', 'APPROVE')
  assert.equal(firstReview.status, 'PENDING')
  assert.equal(club.ownerId, 'owner-1')

  const completed = await service.reviewRecovery(club.id, request.id, 'reviewer-2', 'APPROVE')
  assert.equal(completed.status, 'COMPLETED')
  assert.equal(club.ownerId, 'claimant-1')
  assert.equal(memberships.get('claimant-1').role, 'OWNER')
  assert.equal(memberships.get('reviewer-1').role, 'MEMBER')
  assert.equal(audits.some((event) => event.eventType === 'OWNERSHIP_TRANSFERRED'), true)
})

test('a club with a deleted owner can start recovery without exposing an owner account', async () => {
  const { ClubService } = await loadService()
  const now = new Date('2026-12-20T00:00:00Z')
  const club = {
    id: 'club-1',
    name: 'Arena Club',
    ownerId: null,
    ownerLastActivityAt: now,
  }
  const audits = []
  const request = {
    id: 'recovery-1',
    clubId: club.id,
    requestedById: 'claimant-1',
    reason: 'The previous owner account was deleted.',
    status: 'PENDING',
    contested: false,
    ownerActivityAt: now,
    coolingUntil: new Date(now.getTime() + 7 * 24 * 60 * 60 * 1000),
  }
  const db = {
    $transaction: async (operation) => operation(db),
    $queryRaw: async () => [],
    club: { findUnique: async () => club },
    clubMembership: {
      findUnique: async () => ({ role: 'MEMBER', status: 'ACTIVE' }),
      findMany: async () => [{ userId: 'claimant-1' }],
    },
    user: {
      findUnique: async () => {
        throw new Error('A deleted owner must not be queried')
      },
    },
    clubRecoveryRequest: {
      findFirst: async () => null,
      count: async () => 0,
      create: async () => request,
    },
    clubAuditEvent: {
      create: async ({ data }) => {
        audits.push(data)
        return data
      },
    },
  }

  const created = await new ClubService(db, () => now).requestRecovery(
    club.id,
    'claimant-1',
    request.reason,
  )

  assert.equal(created.status, 'PENDING')
  assert.equal(audits.some((event) => event.eventType === 'RECOVERY_REQUESTED'), true)
  assert.equal(JSON.stringify(audits[0].details).includes('claimant-1'), false)
})
