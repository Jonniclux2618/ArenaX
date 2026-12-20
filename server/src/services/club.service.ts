import { createHash, randomBytes } from 'node:crypto';
import {
  ClubMembershipRole,
  ClubMembershipStatus,
  ClubRecoveryDecision,
  ClubRecoveryStatus,
  InvitationTargetType,
  Prisma,
} from '@prisma/client';
import { DatabaseClient, DatabaseTransactionClient, getDatabaseClient } from './database.service';
import { notificationService } from './notification.service';
import { logger } from './logger.service';
import { HttpError } from '../utils/http-error';

const OWNER_INACTIVITY_MS = 90 * 24 * 60 * 60 * 1000;
const RECOVERY_COOLING_MS = 7 * 24 * 60 * 60 * 1000;
export const CLUB_REPORT_MINIMUM_COHORT = 5;

type OnboardingProgress = {
  profile: boolean;
  rules: boolean;
  safety: boolean;
};

const parseProgress = (value: Prisma.JsonValue): OnboardingProgress => {
  const progress = value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, Prisma.JsonValue>
    : {};
  return {
    profile: progress.profile === true,
    rules: progress.rules === true,
    safety: progress.safety === true,
  };
};

export const getClubOnboardingChecklist = (club: {
  name: string;
  description: string | null;
  rules: string | null;
  safetySettings: Prisma.JsonValue;
  onboardingProgress: Prisma.JsonValue;
}) => {
  const progress = parseProgress(club.onboardingProgress);
  return {
    steps: [
      {
        key: 'profile',
        label: 'Complete the club profile',
        requiredToPublish: false,
        complete: progress.profile,
        recommendation: 'Add a description so members know what the club is about.',
      },
      {
        key: 'rules',
        label: 'Set club rules',
        requiredToPublish: false,
        complete: progress.rules,
        recommendation: 'Write clear expectations for participation and conduct.',
      },
      {
        key: 'safety',
        label: 'Review safety settings',
        requiredToPublish: true,
        complete: progress.safety,
        recommendation: 'Confirm who can discover and join the club.',
      },
    ],
    canPublish: Boolean(club.name.trim()) && progress.safety,
  };
};

const hashToken = (token: string): string =>
  createHash('sha256').update(token).digest('hex');

const asObject = (value: Prisma.JsonValue): Record<string, unknown> =>
  value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : {};

const audit = (
  tx: DatabaseTransactionClient,
  clubId: string,
  actorId: string | null,
  eventType: string,
  details: Record<string, string | number | boolean | null>,
) => tx.clubAuditEvent.create({
  data: { clubId, actorId, eventType, details },
});

export class ClubService {
  constructor(
    private readonly db: DatabaseClient = getDatabaseClient(),
    private readonly now: () => Date = () => new Date(),
  ) {}

  async createClub(ownerId: string, name: string) {
    const cleanName = name.trim();
    if (cleanName.length < 2 || cleanName.length > 60) {
      throw new HttpError(400, 'Club name must be between 2 and 60 characters');
    }

    const slugBase = cleanName.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'club';
    const slug = `${slugBase}-${randomBytes(3).toString('hex')}`;
    const now = this.now();

    return this.db.$transaction(async (tx) => {
      const club = await tx.club.create({
        data: {
          name: cleanName,
          slug,
          ownerId,
          ownerLastActivityAt: now,
          memberships: {
            create: { userId: ownerId, role: ClubMembershipRole.OWNER },
          },
        },
        include: { memberships: true },
      });
      await audit(tx, club.id, ownerId, 'CLUB_CREATED', {});
      return {
        id: club.id,
        name: club.name,
        slug: club.slug,
        description: club.description,
        publishedAt: club.publishedAt,
        role: ClubMembershipRole.OWNER,
        status: ClubMembershipStatus.ACTIVE,
      };
    });
  }

  async getMyClubs(userId: string) {
    const rows = await this.db.clubMembership.findMany({
      where: {
        userId,
        status: { in: [ClubMembershipStatus.ACTIVE, ClubMembershipStatus.PENDING] },
      },
      include: { club: true },
      orderBy: { joinedAt: 'desc' },
    });
    return rows.map(({ club, role, status }) => ({
      id: club.id,
      name: club.name,
      slug: club.slug,
      description: club.description,
      publishedAt: club.publishedAt,
      role,
      status,
    }));
  }

  async listPendingMemberships(clubId: string, actorId: string) {
    const { membership } = await this.getClubMembership(clubId, actorId);
    this.requireManager(membership.role);
    return this.db.clubMembership.findMany({
      where: { clubId, status: ClubMembershipStatus.PENDING },
      include: { user: { select: { id: true, username: true } } },
      orderBy: { createdAt: 'asc' },
    });
  }

  async reviewMembership(
    clubId: string,
    actorId: string,
    userId: string,
    approve: boolean,
  ) {
    return this.db.$transaction(async (tx) => {
      await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${clubId} FOR UPDATE`;
      const { membership } = await this.getClubMembership(clubId, actorId, tx);
      this.requireManager(membership.role);
      const result = await tx.clubMembership.updateMany({
        where: { clubId, userId, status: ClubMembershipStatus.PENDING },
        data: { status: approve ? ClubMembershipStatus.ACTIVE : ClubMembershipStatus.LEFT },
      });
      if (result.count !== 1) throw new HttpError(404, 'Pending membership request not found');
      const updated = await tx.clubMembership.findUniqueOrThrow({
        where: { clubId_userId: { clubId, userId } },
      });
      if (membership.role === ClubMembershipRole.OWNER) {
        await tx.club.update({
          where: { id: clubId },
          data: { ownerLastActivityAt: this.now() },
        });
      }
      await audit(tx, clubId, actorId, approve ? 'MEMBERSHIP_APPROVED' : 'MEMBERSHIP_REJECTED', {});
      return updated;
    });
  }

  async getOnboarding(clubId: string, userId: string) {
    const { club, membership } = await this.getClubMembership(clubId, userId);
    return {
      club: {
        id: club.id,
        name: club.name,
        slug: club.slug,
        description: club.description,
        rules: club.rules,
        safetySettings: club.safetySettings,
        publishedAt: club.publishedAt,
      },
      role: membership.role,
      checklist: getClubOnboardingChecklist(club),
    };
  }

  async updateOnboarding(
    clubId: string,
    actorId: string,
    update: {
      name?: string;
      description?: string | null;
      rules?: string | null;
      safetySettings?: { visibility?: 'PUBLIC' | 'INVITE_ONLY'; requireApproval?: boolean };
      completedSteps?: Partial<OnboardingProgress>;
    },
  ) {
    if (update.name !== undefined) {
      const name = update.name.trim();
      if (name.length < 2 || name.length > 60) {
        throw new HttpError(400, 'Club name must be between 2 and 60 characters');
      }
    }
    if (update.description !== undefined) {
      if (update.description !== null && update.description.length > 500) {
        throw new HttpError(400, 'Club description must not exceed 500 characters');
      }
    }
    if (update.rules !== undefined) {
      if (update.rules !== null && update.rules.length > 5000) {
        throw new HttpError(400, 'Club rules must not exceed 5000 characters');
      }
    }

    return this.db.$transaction(async (tx) => {
      await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${clubId} FOR UPDATE`;
      const { club, membership } = await this.getClubMembership(clubId, actorId, tx);
      this.requireManager(membership.role);
      if (club.publishedAt) {
        throw new HttpError(409, 'Published club onboarding is locked');
      }

      const data: Prisma.ClubUpdateInput = {};
      if (update.name !== undefined) data.name = update.name.trim();
      if (update.description !== undefined) data.description = update.description;
      if (update.rules !== undefined) data.rules = update.rules;

      const rawSettings = asObject(club.safetySettings);
      const settings: {
        visibility: 'PUBLIC' | 'INVITE_ONLY';
        requireApproval: boolean;
      } = {
        visibility: rawSettings.visibility === 'PUBLIC' ? 'PUBLIC' : 'INVITE_ONLY',
        requireApproval: rawSettings.requireApproval === true,
      };
      if (update.safetySettings?.visibility !== undefined) {
        settings.visibility = update.safetySettings.visibility;
      }
      if (update.safetySettings?.requireApproval !== undefined) {
        settings.requireApproval = update.safetySettings.requireApproval;
      }
      if (update.safetySettings) data.safetySettings = settings;

      const progress = parseProgress(club.onboardingProgress);
      if (update.completedSteps) {
        for (const key of ['profile', 'rules', 'safety'] as const) {
          if (update.completedSteps[key] !== undefined) {
            progress[key] = update.completedSteps[key] === true;
          }
        }
      }
      data.onboardingProgress = progress;
      if (membership.role === ClubMembershipRole.OWNER) data.ownerLastActivityAt = this.now();

      const updated = await tx.club.update({ where: { id: clubId }, data });
      await audit(tx, clubId, actorId, 'ONBOARDING_UPDATED', {
        changedName: update.name !== undefined,
        changedDescription: update.description !== undefined,
        changedRules: update.rules !== undefined,
        changedSafetySettings: update.safetySettings !== undefined,
      });
      return {
        club: {
          id: updated.id,
          name: updated.name,
          slug: updated.slug,
          description: updated.description,
          rules: updated.rules,
          safetySettings: updated.safetySettings,
          publishedAt: updated.publishedAt,
        },
        role: membership.role,
        checklist: getClubOnboardingChecklist(updated),
      };
    });
  }

  async publishClub(clubId: string, actorId: string) {
    return this.db.$transaction(async (tx) => {
      await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${clubId} FOR UPDATE`;
      const { club, membership } = await this.getClubMembership(clubId, actorId, tx);
      this.requireManager(membership.role);
      let published = club;
      if (!club.publishedAt) {
        const checklist = getClubOnboardingChecklist(club);
        if (!checklist.canPublish) {
          throw new HttpError(409, 'Review the required safety settings before publishing');
        }
        published = await tx.club.update({
          where: { id: clubId },
          data: {
            publishedAt: this.now(),
            ...(membership.role === ClubMembershipRole.OWNER
              ? { ownerLastActivityAt: this.now() }
              : {}),
          },
        });
        await audit(tx, clubId, actorId, 'CLUB_PUBLISHED', {});
      }
      return {
        id: published.id,
        name: published.name,
        slug: published.slug,
        description: published.description,
        publishedAt: published.publishedAt,
        role: membership.role,
        status: membership.status,
      };
    });
  }

  async createInvitationLink(
    actorId: string,
    targetType: InvitationTargetType,
    targetId: string,
    options: { expiresInHours?: number; maxUses?: number } = {},
  ) {
    const expiresInHours = options.expiresInHours ?? 168;
    const maxUses = options.maxUses ?? 10;
    if (!Number.isInteger(expiresInHours) || expiresInHours < 1 || expiresInHours > 720) {
      throw new HttpError(400, 'Invitation expiry must be between 1 and 720 hours');
    }
    if (!Number.isInteger(maxUses) || maxUses < 1 || maxUses > 1000) {
      throw new HttpError(400, 'Invitation use limit must be between 1 and 1000');
    }

    const token = randomBytes(32).toString('base64url');
    const expiresAt = new Date(this.now().getTime() + expiresInHours * 60 * 60 * 1000);
    const link = await this.db.$transaction(async (tx) => {
      let clubId: string | null = null;
      let tournamentId: string | null = null;
      let updateOwnerActivity = false;
      if (targetType === InvitationTargetType.CLUB) {
        await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${targetId} FOR UPDATE`;
        const { club, membership } = await this.getClubMembership(targetId, actorId, tx);
        this.requireManager(membership.role);
        clubId = club.id;
        updateOwnerActivity = membership.role === ClubMembershipRole.OWNER;
      } else if (targetType === InvitationTargetType.TOURNAMENT) {
        const tournament = await tx.tournament.findUnique({
          where: { id: targetId },
          select: { id: true, organizerId: true },
        });
        if (!tournament) throw new HttpError(404, 'Event not found');
        if (tournament.organizerId !== actorId) {
          throw new HttpError(403, 'Only the event organizer can create invitations');
        }
        tournamentId = tournament.id;
      } else {
        throw new HttpError(400, 'Unsupported invitation target');
      }

      const created = await tx.invitationLink.create({
        data: {
          targetType,
          clubId,
          tournamentId,
          createdById: actorId,
          tokenHash: hashToken(token),
          expiresAt,
          maxUses,
        },
      });
      if (clubId && updateOwnerActivity) {
        await tx.club.update({
          where: { id: clubId },
          data: { ownerLastActivityAt: this.now() },
        });
      }
      if (clubId) await audit(tx, clubId, actorId, 'INVITATION_CREATED', { invitationId: created.id });
      return created;
    });

    if (targetType === InvitationTargetType.TOURNAMENT) {
      logger.info('Event invitation created', { invitationId: link.id });
    }

    // The raw capability is returned once and is never stored or written to audit logs.
    return { id: link.id, token, targetType, expiresAt: link.expiresAt, maxUses };
  }

  async revokeInvitationLink(actorId: string, invitationId: string) {
    const revoked = await this.db.$transaction(async (tx) => {
      const link = await tx.invitationLink.findUnique({ where: { id: invitationId } });
      if (!link) throw new HttpError(404, 'Invitation not found');
      let ownerAction = false;
      if (link.targetType === InvitationTargetType.CLUB && link.clubId) {
        await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${link.clubId} FOR UPDATE`;
        const { membership } = await this.getClubMembership(link.clubId, actorId, tx);
        this.requireManager(membership.role);
        ownerAction = membership.role === ClubMembershipRole.OWNER;
      } else if (link.targetType === InvitationTargetType.TOURNAMENT && link.tournamentId) {
        const tournament = await tx.tournament.findUnique({
          where: { id: link.tournamentId },
          select: { organizerId: true },
        });
        if (!tournament || tournament.organizerId !== actorId) {
          throw new HttpError(403, 'Only the event organizer can revoke invitations');
        }
      }

      const result = await tx.invitationLink.updateMany({
        where: { id: invitationId, revokedAt: null },
        data: { revokedAt: this.now() },
      });
      if (result.count === 0) throw new HttpError(409, 'Invitation is already revoked');
      if (link.clubId) {
        if (ownerAction) {
          await tx.club.update({
            where: { id: link.clubId },
            data: { ownerLastActivityAt: this.now() },
          });
        }
        await audit(tx, link.clubId, actorId, 'INVITATION_REVOKED', { invitationId });
      }
      return { count: result.count, isEventInvitation: link.tournamentId !== null };
    });
    if (revoked.isEventInvitation) logger.info('Event invitation revoked', { invitationId });
    return { revoked: revoked.count === 1 };
  }

  async previewInvitation(token: string) {
    const link = await this.findUsableInvitation(token);
    const target = link.targetType === InvitationTargetType.CLUB
      ? {
          kind: 'club' as const,
          id: link.club!.id,
          name: link.club!.name,
          slug: link.club!.slug,
        }
      : {
          kind: 'event' as const,
          id: link.tournament!.id,
          name: link.tournament!.name,
        };
    return {
      target,
      expiresAt: link.expiresAt,
      remainingUses: link.maxUses - link.uses,
    };
  }

  async acceptInvitation(token: string, userId: string) {
    return this.db.$transaction(async (tx) => {
      const link = await this.findInvitation(token, tx);
      await tx.$queryRaw`SELECT "id" FROM "InvitationLink" WHERE "id" = ${link.id} FOR UPDATE`;
      const redemption = await tx.invitationRedemption.findUnique({
        where: { invitationId_userId: { invitationId: link.id, userId } },
      });
      if (redemption) {
        if (link.clubId) {
          const membership = await tx.clubMembership.findUnique({
            where: { clubId_userId: { clubId: link.clubId, userId } },
          });
          if (membership?.status === ClubMembershipStatus.SUSPENDED) {
            throw new HttpError(403, 'Club membership is suspended');
          }
          if (membership?.status === ClubMembershipStatus.ACTIVE) {
            return {
              alreadyMember: true,
              pendingApproval: false,
              target: { kind: 'club' as const, id: link.club!.id, slug: link.club!.slug },
            };
          }
          if (membership?.status === ClubMembershipStatus.PENDING) {
            return {
              alreadyMember: false,
              pendingApproval: true,
              target: { kind: 'club' as const, id: link.club!.id, slug: link.club!.slug },
            };
          }
          throw new HttpError(409, 'This invitation has already been redeemed');
        }
        return {
          alreadyMember: false,
          target: { kind: 'event' as const, id: link.tournamentId! },
          redirectPath: `/tournaments/${link.tournamentId}`,
        };
      }

      this.assertInvitationUsable(link);
      if (link.targetType === InvitationTargetType.CLUB && link.clubId) {
        const existing = await tx.clubMembership.findUnique({
          where: { clubId_userId: { clubId: link.clubId, userId } },
        });
        if (existing?.status === ClubMembershipStatus.SUSPENDED) {
          throw new HttpError(403, 'Club membership is suspended');
        }
        if (existing?.status === ClubMembershipStatus.ACTIVE) {
          return {
            alreadyMember: true,
            pendingApproval: false,
            target: { kind: 'club' as const, id: link.club!.id, slug: link.club!.slug },
          };
        }
        if (existing?.status === ClubMembershipStatus.PENDING) {
          return {
            alreadyMember: false,
            pendingApproval: true,
            target: { kind: 'club' as const, id: link.club!.id, slug: link.club!.slug },
          };
        }
      }

      const claimed = await tx.invitationLink.updateMany({
        where: {
          id: link.id,
          revokedAt: null,
          expiresAt: { gt: this.now() },
          uses: { lt: link.maxUses },
        },
        data: { uses: { increment: 1 } },
      });
      if (claimed.count !== 1) throw new HttpError(410, 'Invitation has expired or reached its use limit');
      await tx.invitationRedemption.create({
        data: { invitationId: link.id, userId },
      });

      if (link.targetType === InvitationTargetType.CLUB && link.clubId) {
        const pendingApproval = asObject(link.club!.safetySettings).requireApproval === true;
        const status = pendingApproval
          ? ClubMembershipStatus.PENDING
          : ClubMembershipStatus.ACTIVE;
        if (await tx.clubMembership.findUnique({
          where: { clubId_userId: { clubId: link.clubId, userId } },
        })) {
          await tx.clubMembership.update({
            where: { clubId_userId: { clubId: link.clubId, userId } },
            data: { status, role: ClubMembershipRole.MEMBER },
          });
        } else {
          await tx.clubMembership.create({
            data: { clubId: link.clubId, userId, role: ClubMembershipRole.MEMBER, status },
          });
        }
        await audit(tx, link.clubId, userId, 'MEMBER_JOINED', { invitationId: link.id });
        return {
          alreadyMember: false,
          pendingApproval,
          target: { kind: 'club' as const, id: link.club!.id, slug: link.club!.slug },
        };
      }

      if (link.tournamentId) {
        return {
          alreadyMember: false,
          pendingApproval: false,
          target: { kind: 'event' as const, id: link.tournamentId },
          redirectPath: `/tournaments/${link.tournamentId}`,
        };
      }
      throw new HttpError(410, 'Invitation target is no longer available');
    });
  }

  async getParticipationReport(
    clubId: string,
    actorId: string,
    periodDays: 7 | 30 | 90 = 30,
  ) {
    const { membership } = await this.getClubMembership(clubId, actorId);
    this.requireManager(membership.role);
    const since = new Date(this.now().getTime() - periodDays * 24 * 60 * 60 * 1000);
    const rows = await this.db.$queryRaw<Array<{
      participatingMembers: bigint | number;
      finalizedMatches: bigint | number;
      participations: bigint | number;
      wins: bigint | number;
      losses: bigint | number;
      draws: bigint | number;
    }>>`
      WITH participation AS (
        SELECT m."id" AS "matchId", m."playerAId" AS "memberId", m."winnerId" AS "winnerId"
        FROM "Match" m
        JOIN "ClubMembership" cm
          ON cm."clubId" = ${clubId}
         AND cm."userId" = m."playerAId"
         AND cm."status" = 'ACTIVE'
        WHERE m."status" = 'FINALIZED' AND m."endedAt" IS NOT NULL AND m."endedAt" >= ${since}
        UNION ALL
        SELECT m."id" AS "matchId", m."playerBId" AS "memberId", m."winnerId" AS "winnerId"
        FROM "Match" m
        JOIN "ClubMembership" cm
          ON cm."clubId" = ${clubId}
         AND cm."userId" = m."playerBId"
         AND cm."status" = 'ACTIVE'
        WHERE m."status" = 'FINALIZED' AND m."endedAt" IS NOT NULL AND m."endedAt" >= ${since}
      )
      SELECT
        COUNT(DISTINCT "memberId") AS "participatingMembers",
        COUNT(DISTINCT "matchId") AS "finalizedMatches",
        COUNT(*) AS "participations",
        COUNT(*) FILTER (WHERE "winnerId" = "memberId") AS "wins",
        COUNT(*) FILTER (WHERE "winnerId" IS NOT NULL AND "winnerId" <> "memberId") AS "losses",
        COUNT(*) FILTER (WHERE "winnerId" IS NULL) AS "draws"
      FROM participation
    `;
    const aggregate = rows[0] ?? {
      participatingMembers: 0,
      finalizedMatches: 0,
      participations: 0,
      wins: 0,
      losses: 0,
      draws: 0,
    };
    const participatingMembers = Number(aggregate.participatingMembers);
    if (participatingMembers < CLUB_REPORT_MINIMUM_COHORT) {
      return {
        suppressed: true,
        reason: 'MINIMUM_COHORT_NOT_MET',
        minimumCohortSize: CLUB_REPORT_MINIMUM_COHORT,
        periodDays,
      };
    }
    return {
      suppressed: false,
      periodDays,
      participatingMembers,
      finalizedMatches: Number(aggregate.finalizedMatches),
      participations: Number(aggregate.participations),
      outcomes: {
        wins: Number(aggregate.wins),
        losses: Number(aggregate.losses),
        draws: Number(aggregate.draws),
      },
    };
  }

  async requestRecovery(clubId: string, actorId: string, reason: string) {
    const cleanReason = reason.trim();
    if (cleanReason.length < 10 || cleanReason.length > 500) {
      throw new HttpError(400, 'Recovery reason must be between 10 and 500 characters');
    }
    const now = this.now();
    const recovery = await this.db.$transaction(async (tx) => {
      await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${clubId} FOR UPDATE`;
      const { club, membership } = await this.getClubMembership(clubId, actorId, tx);
      if (membership.role === ClubMembershipRole.OWNER) {
        throw new HttpError(409, 'The current owner cannot request ownership recovery');
      }
      const owner = club.ownerId
        ? await tx.user.findUnique({
            where: { id: club.ownerId },
            select: { deletedAt: true },
          })
        : null;
      const ownerInactive = club.ownerLastActivityAt.getTime() <= now.getTime() - OWNER_INACTIVITY_MS;
      if (!ownerInactive && club.ownerId && !owner?.deletedAt) {
        throw new HttpError(409, 'Club ownership is not yet eligible for recovery');
      }
      const duplicate = await tx.clubRecoveryRequest.findFirst({
        where: { clubId, requestedById: actorId, status: ClubRecoveryStatus.PENDING },
      });
      if (duplicate) {
        return { request: duplicate, notifyUserIds: [] as string[], clubName: club.name };
      }

      const existing = await tx.clubRecoveryRequest.count({
        where: { clubId, status: ClubRecoveryStatus.PENDING },
      });
      if (existing > 0) {
        const competingRequests = await tx.clubRecoveryRequest.findMany({
          where: { clubId, status: ClubRecoveryStatus.PENDING },
          select: { id: true },
        });
        await tx.clubRecoveryRequest.updateMany({
          where: { clubId, status: ClubRecoveryStatus.PENDING },
          data: { contested: true },
        });
        for (const competingRequest of competingRequests) {
          await audit(tx, clubId, actorId, 'RECOVERY_CONTESTED', {
            requestId: competingRequest.id,
          });
        }
      }
      const request = await tx.clubRecoveryRequest.create({
        data: {
          clubId,
          requestedById: actorId,
          reason: cleanReason,
          contested: existing > 0,
          ownerActivityAt: club.ownerLastActivityAt,
          coolingUntil: new Date(now.getTime() + RECOVERY_COOLING_MS),
        },
      });
      await audit(tx, clubId, actorId, 'RECOVERY_REQUESTED', {
        requestId: request.id,
        contested: request.contested,
      });
      const members = await tx.clubMembership.findMany({
        where: { clubId, status: ClubMembershipStatus.ACTIVE },
        select: { userId: true },
      });
      return {
        request,
        notifyUserIds: [...new Set([
          ...(club.ownerId ? [club.ownerId] : []),
          ...members.map((member) => member.userId),
        ])],
        clubName: club.name,
      };
    });

    if (recovery.notifyUserIds.length > 0) {
      await notificationService.batchSendNotifications(
        recovery.notifyUserIds,
        'club_recovery_requested',
        'Club ownership recovery requested',
        `A member requested ownership recovery for ${recovery.clubName}. Review the club recovery request.`,
      );
    }
    return recovery.request;
  }

  async listRecoveryRequests(clubId: string, actorId: string) {
    await this.getClubMembership(clubId, actorId);
    return this.db.clubRecoveryRequest.findMany({
      where: { clubId },
      include: {
        requestedBy: { select: { id: true, username: true } },
        reviews: { select: { reviewerId: true, decision: true, createdAt: true } },
      },
      orderBy: { createdAt: 'desc' },
    });
  }

  async reviewRecovery(
    clubId: string,
    requestId: string,
    reviewerId: string,
    decision: ClubRecoveryDecision,
    reason?: string,
  ) {
    return this.db.$transaction(async (tx) => {
      await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${clubId} FOR UPDATE`;
      const { club, membership } = await this.getClubMembership(clubId, reviewerId, tx);
      if (membership.role === ClubMembershipRole.OWNER) {
        throw new HttpError(403, 'The current owner cannot approve a recovery request');
      }
      const request = await tx.clubRecoveryRequest.findFirst({
        where: { id: requestId, clubId, status: ClubRecoveryStatus.PENDING },
      });
      if (!request) throw new HttpError(404, 'Pending recovery request not found');
      if (request.requestedById === reviewerId) {
        throw new HttpError(403, 'Recovery requesters cannot review their own request');
      }
      if (decision !== ClubRecoveryDecision.APPROVE && decision !== ClubRecoveryDecision.REJECT) {
        throw new HttpError(400, 'Invalid recovery decision');
      }
      if (reason && reason.length > 500) throw new HttpError(400, 'Review reason must not exceed 500 characters');
      const previousReview = await tx.clubRecoveryReview.findUnique({
        where: { requestId_reviewerId: { requestId, reviewerId } },
      });
      if (previousReview) throw new HttpError(409, 'You have already reviewed this request');

      await tx.clubRecoveryReview.create({
        data: { requestId, reviewerId, decision, reason: reason?.trim() || null },
      });
      if (decision === ClubRecoveryDecision.REJECT) {
        const rejected = await tx.clubRecoveryRequest.update({
          where: { id: requestId },
          data: { status: ClubRecoveryStatus.REJECTED },
        });
        await audit(tx, clubId, reviewerId, 'RECOVERY_REJECTED', { requestId });
        return rejected;
      }
      await audit(tx, clubId, reviewerId, 'RECOVERY_APPROVED', {
        requestId,
        contested: request.contested,
      });
      return this.tryCompleteRecovery(tx, club, request, reviewerId);
    });
  }

  async completeRecovery(clubId: string, requestId: string, actorId: string) {
    return this.db.$transaction(async (tx) => {
      await tx.$queryRaw`SELECT "id" FROM "Club" WHERE "id" = ${clubId} FOR UPDATE`;
      const { club } = await this.getClubMembership(clubId, actorId, tx);
      const request = await tx.clubRecoveryRequest.findFirst({
        where: { id: requestId, clubId, status: ClubRecoveryStatus.PENDING },
      });
      if (!request) throw new HttpError(404, 'Pending recovery request not found');
      return this.tryCompleteRecovery(tx, club, request, actorId);
    });
  }

  private async tryCompleteRecovery(
    tx: DatabaseTransactionClient,
    club: { id: string; ownerId: string | null; ownerLastActivityAt: Date },
    request: {
      id: string;
      clubId: string;
      requestedById: string;
      status: ClubRecoveryStatus;
      contested: boolean;
      ownerActivityAt: Date;
      coolingUntil: Date;
    },
    actorId: string,
  ) {
    if (this.now() < request.coolingUntil) return { ...request, status: ClubRecoveryStatus.PENDING };
    const ownerReturned = club.ownerLastActivityAt.getTime() > request.ownerActivityAt.getTime();
    if (ownerReturned) {
      const rejected = await tx.clubRecoveryRequest.update({
        where: { id: request.id },
        data: { status: ClubRecoveryStatus.REJECTED },
      });
      await audit(tx, club.id, actorId, 'RECOVERY_CANCELLED_OWNER_ACTIVE', { requestId: request.id });
      return rejected;
    }

    const reviews = await tx.clubRecoveryReview.findMany({
      where: {
        requestId: request.id,
        decision: ClubRecoveryDecision.APPROVE,
        reviewerId: {
          notIn: [request.requestedById, ...(club.ownerId ? [club.ownerId] : [])],
        },
      },
      select: { reviewerId: true },
    });
    const activeReviewers = await tx.clubMembership.findMany({
      where: {
        clubId: club.id,
        status: ClubMembershipStatus.ACTIVE,
        userId: { in: reviews.map((review) => review.reviewerId) },
      },
      select: { userId: true },
    });
    const requiredReviews = request.contested ? 2 : 1;
    if (new Set(activeReviewers.map((reviewer) => reviewer.userId)).size < requiredReviews) {
      return { ...request, status: ClubRecoveryStatus.PENDING };
    }

    const claimantMembership = await tx.clubMembership.findUnique({
      where: {
        clubId_userId: { clubId: club.id, userId: request.requestedById },
      },
    });
    if (!claimantMembership || claimantMembership.status !== ClubMembershipStatus.ACTIVE) {
      const rejected = await tx.clubRecoveryRequest.update({
        where: { id: request.id },
        data: { status: ClubRecoveryStatus.REJECTED },
      });
      await audit(tx, club.id, actorId, 'RECOVERY_CANCELLED_REQUESTER_INACTIVE', { requestId: request.id });
      return rejected;
    }

    const now = this.now();
    await tx.clubMembership.updateMany({
      where: { clubId: club.id, role: ClubMembershipRole.OWNER },
      data: { role: ClubMembershipRole.ADMIN },
    });
    await tx.clubMembership.update({
      where: { clubId_userId: { clubId: club.id, userId: request.requestedById } },
      data: { role: ClubMembershipRole.OWNER },
    });
    await tx.club.update({
      where: { id: club.id },
      data: { ownerId: request.requestedById, ownerLastActivityAt: now },
    });
    const completed = await tx.clubRecoveryRequest.update({
      where: { id: request.id },
      data: { status: ClubRecoveryStatus.COMPLETED, completedAt: now },
    });
    const competing = await tx.clubRecoveryRequest.findMany({
      where: { clubId: club.id, status: ClubRecoveryStatus.PENDING, id: { not: request.id } },
      select: { id: true },
    });
    if (competing.length > 0) {
      await tx.clubRecoveryRequest.updateMany({
        where: { id: { in: competing.map(({ id }) => id) } },
        data: { status: ClubRecoveryStatus.REJECTED },
      });
      for (const competingRequest of competing) {
        await audit(tx, club.id, actorId, 'RECOVERY_CANCELLED_COMPETING_TRANSFER', {
          requestId: competingRequest.id,
          completedRequestId: request.id,
        });
      }
    }
    await audit(tx, club.id, actorId, 'OWNERSHIP_TRANSFERRED', {
      requestId: request.id,
      competingRequestsRejected: competing.length,
    });
    return completed;
  }

  private async findUsableInvitation(
    token: string,
    db: DatabaseClient | DatabaseTransactionClient = this.db,
  ) {
    const link = await this.findInvitation(token, db);
    this.assertInvitationUsable(link);
    return link;
  }

  private async findInvitation(
    token: string,
    db: DatabaseClient | DatabaseTransactionClient,
  ) {
    if (!/^[A-Za-z0-9_-]{40,50}$/.test(token)) {
      throw new HttpError(404, 'Invitation not found');
    }
    const link = await db.invitationLink.findUnique({
      where: { tokenHash: hashToken(token) },
      include: {
        club: { select: { id: true, name: true, slug: true, safetySettings: true } },
        tournament: { select: { id: true, name: true } },
      },
    });
    if (!link) throw new HttpError(404, 'Invitation not found');
    return link;
  }

  private assertInvitationUsable(link: Awaited<ReturnType<ClubService['findInvitation']>>) {
    if (link.revokedAt || link.expiresAt <= this.now() || link.uses >= link.maxUses) {
      throw new HttpError(410, 'Invitation has expired or reached its use limit');
    }
  }

  private async getClubMembership(
    clubId: string,
    userId: string,
    db: DatabaseClient | DatabaseTransactionClient = this.db,
  ) {
    const club = await db.club.findUnique({ where: { id: clubId } });
    if (!club) throw new HttpError(404, 'Club not found');
    const membership = await db.clubMembership.findUnique({
      where: { clubId_userId: { clubId, userId } },
    });
    if (!membership || membership.status !== ClubMembershipStatus.ACTIVE) {
      throw new HttpError(403, 'Active club membership is required');
    }
    return { club, membership };
  }

  private requireManager(role: ClubMembershipRole) {
    if (role !== ClubMembershipRole.OWNER && role !== ClubMembershipRole.ADMIN) {
      throw new HttpError(403, 'Club owner or admin role is required');
    }
  }
}

export const defaultClubService = new ClubService();
