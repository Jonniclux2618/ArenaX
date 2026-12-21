import {
  ClubMembershipStatus,
  ClubRole,
  ClubStatus,
  ClubVisibility,
} from '@prisma/client';
import { createHash, randomUUID } from 'crypto';
import { DatabaseClient, DatabaseTransactionClient, getDatabaseClient } from './database.service';
import { logger } from './logger.service';
import { HttpError } from '../utils/http-error';

export interface CreateClubInput {
  name: string;
  description: string;
  gameId: string;
  isRecruiting?: boolean;
  minRating?: number;
  maxRating?: number;
  maxMembers?: number;
}

export interface ClubAuditContext {
  requestId?: string;
  idempotencyKey?: string;
}

type ClubPermission = 'APPLICATIONS_READ' | 'APPLICATIONS_DECIDE' | 'ROLES_MANAGE';
type ClubRoleSource = DatabaseClient | DatabaseTransactionClient;

const rolePermissions: Record<ClubRole, ReadonlySet<ClubPermission>> = {
  [ClubRole.OWNER]: new Set(['APPLICATIONS_READ', 'APPLICATIONS_DECIDE', 'ROLES_MANAGE']),
  [ClubRole.ADMIN]: new Set(['APPLICATIONS_READ', 'APPLICATIONS_DECIDE', 'ROLES_MANAGE']),
  [ClubRole.MODERATOR]: new Set(['APPLICATIONS_READ', 'APPLICATIONS_DECIDE']),
  [ClubRole.MEMBER]: new Set(),
};

const clubMutationSelect = {
  id: true,
  slug: true,
  name: true,
  description: true,
  gameId: true,
  visibility: true,
  status: true,
  isRecruiting: true,
  minRating: true,
  maxRating: true,
  maxMembers: true,
  createdAt: true,
  updatedAt: true,
} as const;

export function canManageClubRole(role: ClubRole, permission: ClubPermission): boolean {
  return rolePermissions[role].has(permission);
}

export function createClubSlug(name: string): string {
  const normalized = name
    .normalize('NFKD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')
    .slice(0, 48);

  return `${normalized || 'club'}-${randomUUID().slice(0, 8)}`;
}

export class ClubService {
  private readonly db: DatabaseClient;

  constructor(db: DatabaseClient = getDatabaseClient()) {
    this.db = db;
  }

  async listPublicClubs(filters: {
    search?: string;
    gameId?: string;
    recruitingOnly?: boolean;
    rating?: number;
    limit?: number;
  }) {
    const limit = filters.limit ?? 24;
    if (!Number.isInteger(limit) || limit < 1 || limit > 50) {
      throw new HttpError(400, 'limit must be an integer between 1 and 50');
    }

    const ratingFilter = filters.rating === undefined ? undefined : this.validateRating(filters.rating);
    const clubs = await this.db.club.findMany({
      where: {
        status: ClubStatus.ACTIVE,
        visibility: ClubVisibility.PUBLIC,
        ...(filters.recruitingOnly ? { isRecruiting: true } : {}),
        ...(filters.gameId ? { gameId: filters.gameId } : {}),
        ...(filters.search
          ? {
              OR: [
                { name: { contains: filters.search, mode: 'insensitive' } },
                { description: { contains: filters.search, mode: 'insensitive' } },
              ],
            }
          : {}),
        ...(ratingFilter === undefined
          ? {}
          : {
              AND: [
                { OR: [{ minRating: null }, { minRating: { lte: ratingFilter } }] },
                { OR: [{ maxRating: null }, { maxRating: { gte: ratingFilter } }] },
              ],
            }),
      },
      orderBy: [{ isRecruiting: 'desc' }, { name: 'asc' }],
      take: limit,
      select: {
        id: true,
        slug: true,
        name: true,
        description: true,
        gameId: true,
        isRecruiting: true,
        minRating: true,
        maxRating: true,
        maxMembers: true,
        owner: { select: { username: true } },
        _count: { select: { memberships: { where: { status: ClubMembershipStatus.ACTIVE } } } },
      },
    });

    return clubs.map(({ _count, ...club }) => ({
      ...club,
      memberCount: _count.memberships,
    }));
  }

  async listPendingReviewClubs() {
    return this.db.club.findMany({
      where: { status: ClubStatus.PENDING_REVIEW },
      orderBy: { createdAt: 'asc' },
      select: {
        id: true,
        slug: true,
        name: true,
        description: true,
        gameId: true,
        createdAt: true,
        owner: { select: { username: true } },
      },
    });
  }

  async getPublicClub(slug: string) {
    const club = await this.db.club.findFirst({
      where: {
        slug,
        status: ClubStatus.ACTIVE,
        visibility: ClubVisibility.PUBLIC,
      },
      select: {
        id: true,
        slug: true,
        name: true,
        description: true,
        gameId: true,
        isRecruiting: true,
        minRating: true,
        maxRating: true,
        maxMembers: true,
        owner: { select: { username: true } },
        _count: { select: { memberships: { where: { status: ClubMembershipStatus.ACTIVE } } } },
      },
    });

    if (!club) {
      throw new HttpError(404, 'Club not found');
    }

    const { _count, ...preview } = club;
    return { ...preview, memberCount: _count.memberships };
  }

  async getMembershipState(clubId: string, userId?: string) {
    if (!userId) return { status: 'NONE' as const };
    const membership = await this.db.clubMembership.findUnique({
      where: { clubId_userId: { clubId, userId } },
      select: { id: true, role: true, status: true },
    });
    return membership ?? { status: 'NONE' as const };
  }

  async createClub(ownerId: string, input: CreateClubInput, context: ClubAuditContext = {}) {
    const name = this.requiredText(input.name, 'name', 3, 60);
    const description = this.requiredText(input.description, 'description', 5, 1000);
    const gameId = this.requiredText(input.gameId, 'gameId', 1, 80);
    const minRating = input.minRating === undefined ? null : this.validateRating(input.minRating);
    const maxRating = input.maxRating === undefined ? null : this.validateRating(input.maxRating);
    const maxMembers = input.maxMembers ?? 50;

    if (minRating !== null && maxRating !== null && minRating > maxRating) {
      throw new HttpError(400, 'minRating cannot exceed maxRating');
    }
    if (input.isRecruiting !== undefined && typeof input.isRecruiting !== 'boolean') {
      throw new HttpError(400, 'isRecruiting must be a boolean');
    }
    if (!Number.isInteger(maxMembers) || maxMembers < 2 || maxMembers > 200) {
      throw new HttpError(400, 'maxMembers must be an integer between 2 and 200');
    }
    if (
      context.idempotencyKey !== undefined &&
      (context.idempotencyKey.length < 8 || context.idempotencyKey.length > 128)
    ) {
      throw new HttpError(400, 'Idempotency-Key must contain between 8 and 128 characters');
    }
    const requestHash = createHash('sha256')
      .update(
        JSON.stringify({
          name,
          description,
          gameId,
          minRating,
          maxRating,
          maxMembers,
          isRecruiting: input.isRecruiting ?? true,
        }),
      )
      .digest('hex');
    const requestKeyHash = context.idempotencyKey
      ? createHash('sha256').update(context.idempotencyKey).digest('hex')
      : null;

    if (requestKeyHash) {
      const replay = await this.db.club.findUnique({
        where: {
          ownerId_createRequestKey: { ownerId, createRequestKey: requestKeyHash },
        },
        select: { ...clubMutationSelect, createRequestHash: true },
      });
      if (replay) {
        if (replay.createRequestHash !== requestHash) {
          throw new HttpError(409, 'Idempotency-Key was already used for a different club request');
        }
        const { createRequestHash: _requestHash, ...safeReplay } = replay;
        return safeReplay;
      }
    }

    try {
      const club = await this.db.$transaction(async (tx) => {
        const created = await tx.club.create({
          data: {
            slug: createClubSlug(name),
            name,
            description,
            gameId,
            isRecruiting: input.isRecruiting ?? true,
            minRating,
            maxRating,
            maxMembers,
            createRequestKey: requestKeyHash,
            createRequestHash: requestKeyHash ? requestHash : null,
            ownerId,
            status: ClubStatus.PENDING_REVIEW,
            visibility: ClubVisibility.PUBLIC,
          },
          select: clubMutationSelect,
        });
        await tx.clubMembership.create({
          data: {
            clubId: created.id,
            userId: ownerId,
            role: ClubRole.OWNER,
            status: ClubMembershipStatus.ACTIVE,
          },
        });
        await this.recordAudit(tx, {
          clubId: created.id,
          actorId: ownerId,
          action: 'club.created',
          requestId: context.requestId,
        });
        return created;
      });

      logger.info('Club submitted for review', { clubId: club.id, actorId: ownerId });
      return club;
    } catch (error) {
      if (requestKeyHash && this.isUniqueViolation(error)) {
        const replay = await this.db.club.findUnique({
          where: {
            ownerId_createRequestKey: { ownerId, createRequestKey: requestKeyHash },
          },
          select: { ...clubMutationSelect, createRequestHash: true },
        });
        if (replay) {
          if (replay.createRequestHash !== requestHash) {
            throw new HttpError(409, 'Idempotency-Key was already used for a different club request');
          }
          const { createRequestHash: _requestHash, ...safeReplay } = replay;
          return safeReplay;
        }
      }
      logger.error('Failed to create club', { error, actorId: ownerId });
      throw error;
    }
  }

  async applyToClub(clubId: string, userId: string, context: ClubAuditContext = {}) {
    try {
      return await this.db.$transaction(
        async (tx) => {
          const club = await tx.club.findFirst({
            where: {
              id: clubId,
              status: ClubStatus.ACTIVE,
              visibility: ClubVisibility.PUBLIC,
            },
            select: { id: true, isRecruiting: true, maxMembers: true },
          });
          if (!club) throw new HttpError(404, 'Club not found');
          if (!club.isRecruiting) {
            throw new HttpError(409, 'This club is not accepting applications');
          }

          const existing = await tx.clubMembership.findUnique({
            where: { clubId_userId: { clubId, userId } },
            select: { id: true, status: true, role: true, createdAt: true, updatedAt: true },
          });
          if (existing?.status === ClubMembershipStatus.ACTIVE) {
            throw new HttpError(409, 'You are already a member of this club');
          }
          if (existing?.status === ClubMembershipStatus.PENDING) {
            return existing;
          }

          const memberCount = await tx.clubMembership.count({
            where: { clubId, status: ClubMembershipStatus.ACTIVE },
          });
          if (memberCount >= club.maxMembers) {
            throw new HttpError(409, 'This club has reached its member limit');
          }

          const application = existing
            ? await tx.clubMembership.update({
                where: { id: existing.id },
                data: {
                  role: ClubRole.MEMBER,
                  status: ClubMembershipStatus.PENDING,
                  decidedById: null,
                },
                select: { id: true, status: true, role: true, createdAt: true, updatedAt: true },
              })
            : await tx.clubMembership.create({
                data: { clubId, userId, role: ClubRole.MEMBER, status: ClubMembershipStatus.PENDING },
                select: { id: true, status: true, role: true, createdAt: true, updatedAt: true },
              });
          await this.recordAudit(tx, {
            clubId,
            actorId: userId,
            action: 'membership.applied',
            targetId: application.id,
            requestId: context.requestId,
          });
          return application;
        },
        { isolationLevel: 'Serializable' },
      );
    } catch (error) {
      if (this.isUniqueViolation(error)) {
        const replay = await this.db.clubMembership.findUnique({
          where: { clubId_userId: { clubId, userId } },
        });
        if (replay?.status === ClubMembershipStatus.PENDING) {
          return replay;
        }
      }
      throw error;
    }
  }

  async withdrawApplication(clubId: string, userId: string, context: ClubAuditContext = {}) {
    return this.db.$transaction(async (tx) => {
      const application = await tx.clubMembership.findUnique({
        where: { clubId_userId: { clubId, userId } },
        select: { id: true, status: true },
      });
      if (!application || application.status !== ClubMembershipStatus.PENDING) {
        throw new HttpError(409, 'No pending application to withdraw');
      }
      const updated = await tx.clubMembership.update({
        where: { id: application.id },
        data: { status: ClubMembershipStatus.WITHDRAWN },
        select: { id: true, status: true },
      });
      await this.recordAudit(tx, {
        clubId,
        actorId: userId,
        action: 'membership.application_withdrawn',
        targetId: application.id,
        requestId: context.requestId,
      });
      return updated;
    });
  }

  async leaveClub(clubId: string, userId: string, context: ClubAuditContext = {}) {
    return this.db.$transaction(async (tx) => {
      const club = await tx.club.findUnique({
        where: { id: clubId },
        select: { ownerId: true },
      });
      if (!club) throw new HttpError(404, 'Club not found');
      const membership = await tx.clubMembership.findUnique({
        where: { clubId_userId: { clubId, userId } },
        select: { id: true, role: true, status: true },
      });
      if (!membership || membership.status !== ClubMembershipStatus.ACTIVE) {
        throw new HttpError(409, 'You are not an active member of this club');
      }
      if (club.ownerId === userId || membership.role === ClubRole.OWNER) {
        throw new HttpError(409, 'Transfer club ownership before leaving');
      }

      const updated = await tx.clubMembership.update({
        where: { id: membership.id },
        data: { status: ClubMembershipStatus.REMOVED },
        select: { id: true, status: true },
      });
      await this.recordAudit(tx, {
        clubId,
        actorId: userId,
        action: 'membership.left',
        targetId: membership.id,
        requestId: context.requestId,
      });
      return updated;
    });
  }

  async listApplications(
    actorId: string,
    clubId: string,
    status: ClubMembershipStatus = ClubMembershipStatus.PENDING,
  ) {
    const role = await this.getClubRole(this.db, clubId, actorId);
    this.assertPermission(role, 'APPLICATIONS_READ');
    return this.db.clubMembership.findMany({
      where: { clubId, status },
      orderBy: { createdAt: 'asc' },
      select: {
        id: true,
        status: true,
        role: true,
        createdAt: true,
        user: { select: { id: true, username: true, avatarUrl: true } },
      },
    });
  }

  async decideApplication(
    actorId: string,
    clubId: string,
    applicationId: string,
    decision: 'approve' | 'reject',
    context: ClubAuditContext = {},
  ) {
    return this.db.$transaction(
      async (tx) => {
        const role = await this.getClubRole(tx, clubId, actorId);
        this.assertPermission(role, 'APPLICATIONS_DECIDE');
        const application = await tx.clubMembership.findFirst({
          where: { id: applicationId, clubId, status: ClubMembershipStatus.PENDING },
          select: { id: true, userId: true },
        });
        if (!application) throw new HttpError(409, 'Application is no longer pending');

        if (decision === 'approve') {
          const club = await tx.club.findUnique({
            where: { id: clubId },
            select: { maxMembers: true },
          });
          const memberCount = await tx.clubMembership.count({
            where: { clubId, status: ClubMembershipStatus.ACTIVE },
          });
          if (!club || memberCount >= club.maxMembers) {
            throw new HttpError(409, 'This club has reached its member limit');
          }
        }

        const status =
          decision === 'approve' ? ClubMembershipStatus.ACTIVE : ClubMembershipStatus.REJECTED;
        const result = await tx.clubMembership.updateMany({
          where: { id: application.id, status: ClubMembershipStatus.PENDING },
          data: { status, decidedById: actorId },
        });
        if (result.count !== 1) throw new HttpError(409, 'Application is no longer pending');

        await this.recordAudit(tx, {
          clubId,
          actorId,
          action:
            decision === 'approve'
              ? 'membership.application_approved'
              : 'membership.application_rejected',
          targetUserId: application.userId,
          requestId: context.requestId,
          details: { decision },
        });
        return tx.clubMembership.findUniqueOrThrow({
          where: { id: application.id },
          select: { id: true, status: true, role: true, updatedAt: true },
        });
      },
      { isolationLevel: 'Serializable' },
    );
  }

  async changeMemberRole(
    actorId: string,
    clubId: string,
    memberId: string,
    role: ClubRole,
    context: ClubAuditContext = {},
  ) {
    if (role === ClubRole.OWNER) {
      throw new HttpError(400, 'Only admin, moderator, and member roles can be assigned here');
    }
    return this.db.$transaction(async (tx) => {
      const actorRole = await this.getClubRole(tx, clubId, actorId);
      this.assertPermission(actorRole, 'ROLES_MANAGE');
      if (actorRole === ClubRole.ADMIN && role === ClubRole.ADMIN) {
        throw new HttpError(403, 'Only the club owner can assign the admin role');
      }
      const member = await tx.clubMembership.findFirst({
        where: { clubId, userId: memberId, status: ClubMembershipStatus.ACTIVE },
        select: { id: true, role: true },
      });
      if (!member || member.role === ClubRole.OWNER) {
        throw new HttpError(404, 'Active club member not found');
      }
      if (actorRole === ClubRole.ADMIN && member.role === ClubRole.ADMIN) {
        throw new HttpError(403, 'Only the club owner can change an admin role');
      }
      const updated = await tx.clubMembership.update({
        where: { id: member.id },
        data: { role },
        select: { id: true, role: true, status: true, updatedAt: true },
      });
      await this.recordAudit(tx, {
        clubId,
        actorId,
        action: 'membership.role_changed',
        targetUserId: memberId,
        requestId: context.requestId,
        details: { role },
      });
      return updated;
    });
  }

  async updateLifecycle(
    actorId: string,
    platformRole: string,
    clubId: string,
    status: ClubStatus,
    context: ClubAuditContext = {},
  ) {
    if (!Object.values(ClubStatus).includes(status)) {
      throw new HttpError(400, 'Invalid club lifecycle state');
    }
    return this.db.$transaction(async (tx) => {
      const club = await tx.club.findUnique({ where: { id: clubId } });
      if (!club) throw new HttpError(404, 'Club not found');
      const isPlatformModerator = platformRole === 'ADMIN' || platformRole === 'MODERATOR';
      if (!isPlatformModerator && !(club.ownerId === actorId && status === ClubStatus.ARCHIVED)) {
        throw new HttpError(403, 'Only a platform moderator can change this club state');
      }
      const validTransition =
        (club.status === ClubStatus.PENDING_REVIEW &&
          (status === ClubStatus.ACTIVE || status === ClubStatus.ARCHIVED)) ||
        (club.status === ClubStatus.ACTIVE &&
          (status === ClubStatus.SUSPENDED || status === ClubStatus.ARCHIVED)) ||
        (club.status === ClubStatus.SUSPENDED &&
          (status === ClubStatus.ACTIVE || status === ClubStatus.ARCHIVED));
      if (!validTransition) {
        throw new HttpError(409, `Cannot change club state from ${club.status} to ${status}`);
      }

      const updated = await tx.club.update({
        where: { id: clubId },
        data: { status },
        select: { id: true, status: true, updatedAt: true },
      });
      await this.recordAudit(tx, {
        clubId,
        actorId,
        action: 'club.lifecycle_changed',
        requestId: context.requestId,
        details: { from: club.status, to: status },
      });
      return updated;
    });
  }

  async transferOwnership(
    actorId: string,
    clubId: string,
    newOwnerId: string,
    context: ClubAuditContext = {},
  ) {
    return this.db.$transaction(async (tx) => {
      const club = await tx.club.findUnique({ where: { id: clubId }, select: { ownerId: true } });
      if (!club) throw new HttpError(404, 'Club not found');
      if (club.ownerId !== actorId) throw new HttpError(403, 'Only the current owner can transfer ownership');
      if (club.ownerId === newOwnerId) return { clubId, ownerId: newOwnerId };
      if (newOwnerId === actorId) throw new HttpError(400, 'The new owner must be another active member');

      const newOwner = await tx.clubMembership.findFirst({
        where: { clubId, userId: newOwnerId, status: ClubMembershipStatus.ACTIVE },
        select: { id: true },
      });
      if (!newOwner) throw new HttpError(400, 'The new owner must be an active club member');

      await tx.club.update({ where: { id: clubId }, data: { ownerId: newOwnerId } });
      await tx.clubMembership.updateMany({
        where: { clubId, userId: actorId, status: ClubMembershipStatus.ACTIVE },
        data: { role: ClubRole.ADMIN },
      });
      await tx.clubMembership.update({
        where: { id: newOwner.id },
        data: { role: ClubRole.OWNER },
      });
      await this.recordAudit(tx, {
        clubId,
        actorId,
        action: 'club.ownership_transferred',
        targetUserId: newOwnerId,
        requestId: context.requestId,
      });
      return { clubId, ownerId: newOwnerId };
    });
  }

  private async getClubRole(db: ClubRoleSource, clubId: string, userId: string): Promise<ClubRole> {
    const club = await db.club.findUnique({
      where: { id: clubId },
      select: {
        ownerId: true,
        memberships: {
          where: { userId, status: ClubMembershipStatus.ACTIVE },
          select: { role: true },
          take: 1,
        },
      },
    });
    if (!club) throw new HttpError(404, 'Club not found');
    if (club.ownerId === userId) return ClubRole.OWNER;
    const membership = club.memberships[0];
    if (!membership) throw new HttpError(403, 'Active club membership required');
    return membership.role;
  }

  private assertPermission(role: ClubRole, permission: ClubPermission): void {
    if (!canManageClubRole(role, permission)) {
      throw new HttpError(403, 'Insufficient club permissions');
    }
  }

  private async recordAudit(
    db: ClubRoleSource,
    entry: {
      clubId: string;
      actorId: string;
      action: string;
      targetId?: string;
      targetUserId?: string;
      requestId?: string;
      details?: Record<string, string>;
    },
  ): Promise<void> {
    await db.clubAuditEvent.create({
      data: {
        clubId: entry.clubId,
        actorId: entry.actorId,
        action: entry.action,
        targetId: entry.targetId,
        targetUserId: entry.targetUserId,
        requestId: entry.requestId,
        details: entry.details ?? {},
      },
    });
    logger.info('Club action recorded', {
      clubId: entry.clubId,
      actorId: entry.actorId,
      action: entry.action,
      targetId: entry.targetId,
      requestId: entry.requestId,
    });
  }

  private requiredText(value: string, field: string, min: number, max: number): string {
    if (typeof value !== 'string' || value.trim().length < min || value.trim().length > max) {
      throw new HttpError(400, `${field} must contain between ${min} and ${max} characters`);
    }
    return value.trim();
  }

  private validateRating(value: number): number {
    if (!Number.isSafeInteger(value) || value < 0 || value > 10000) {
      throw new HttpError(400, 'rating must be an integer between 0 and 10000');
    }
    return value;
  }

  private isUniqueViolation(error: unknown): boolean {
    return typeof error === 'object' && error !== null && 'code' in error && error.code === 'P2002';
  }
}

export const clubService = new ClubService();
