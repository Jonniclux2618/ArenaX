import { Request, Response, NextFunction } from 'express';
import { ClubMembershipStatus, ClubRole, ClubStatus } from '@prisma/client';
import { ClubService } from '../services/club.service';
import { HttpError } from '../utils/http-error';

export class ClubController {
  constructor(private readonly clubs: ClubService) {}

  async list(req: Request, res: Response, next: NextFunction) {
    try {
      const { search, gameId, recruitingOnly, rating, limit } = req.query;
      if (search !== undefined && typeof search !== 'string') {
        throw new HttpError(400, 'search must be a string');
      }
      if (gameId !== undefined && typeof gameId !== 'string') {
        throw new HttpError(400, 'gameId must be a string');
      }
      if (typeof search === 'string' && search.length > 100) {
        throw new HttpError(400, 'search must be at most 100 characters');
      }
      if (typeof gameId === 'string' && gameId.length > 80) {
        throw new HttpError(400, 'gameId must be at most 80 characters');
      }
      if (recruitingOnly !== undefined && recruitingOnly !== 'true' && recruitingOnly !== 'false') {
        throw new HttpError(400, 'recruitingOnly must be true or false');
      }
      const clubs = await this.clubs.listPublicClubs({
        search: typeof search === 'string' ? search.trim() : undefined,
        gameId: typeof gameId === 'string' ? gameId.trim() : undefined,
        recruitingOnly: recruitingOnly === 'true',
        rating: rating === undefined ? undefined : this.queryInteger(rating, 'rating'),
        limit: limit === undefined ? undefined : this.queryInteger(limit, 'limit'),
      });
      res.json({ success: true, data: clubs });
    } catch (error) {
      next(error);
    }
  }

  async listPendingReview(req: Request, res: Response, next: NextFunction) {
    try {
      const clubs = await this.clubs.listPendingReviewClubs();
      res.json({ success: true, data: clubs });
    } catch (error) {
      next(error);
    }
  }

  async get(req: Request, res: Response, next: NextFunction) {
    try {
      res.json({ success: true, data: await this.clubs.getPublicClub(req.params.slug) });
    } catch (error) {
      next(error);
    }
  }

  async membershipState(req: Request, res: Response, next: NextFunction) {
    try {
      const state = await this.clubs.getMembershipState(req.params.clubId, req.user?.id);
      res.json({ success: true, data: state });
    } catch (error) {
      next(error);
    }
  }

  async create(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      this.requireBodyObject(req);
      const club = await this.clubs.createClub(actorId, req.body, {
        requestId: req.auditContext?.requestId ?? req.requestId,
        idempotencyKey: req.header('Idempotency-Key'),
      });
      res.status(201).json({ success: true, data: club });
    } catch (error) {
      next(error);
    }
  }

  async apply(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const application = await this.clubs.applyToClub(req.params.clubId, actorId, {
        requestId: req.auditContext?.requestId ?? req.requestId,
      });
      res.status(202).json({ success: true, data: application });
    } catch (error) {
      next(error);
    }
  }

  async withdraw(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const application = await this.clubs.withdrawApplication(req.params.clubId, actorId, {
        requestId: req.auditContext?.requestId ?? req.requestId,
      });
      res.json({ success: true, data: application });
    } catch (error) {
      next(error);
    }
  }

  async leave(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const membership = await this.clubs.leaveClub(req.params.clubId, actorId, {
        requestId: req.auditContext?.requestId ?? req.requestId,
      });
      res.json({ success: true, data: membership });
    } catch (error) {
      next(error);
    }
  }

  async listApplications(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const status = req.query.status ?? ClubMembershipStatus.PENDING;
      if (!Object.values(ClubMembershipStatus).includes(status as ClubMembershipStatus)) {
        throw new HttpError(400, 'Invalid application status');
      }
      const applications = await this.clubs.listApplications(
        actorId,
        req.params.clubId,
        status as ClubMembershipStatus,
      );
      res.json({ success: true, data: applications });
    } catch (error) {
      next(error);
    }
  }

  async decideApplication(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const { decision } = this.requireBodyObject(req) as { decision?: unknown };
      if (decision !== 'approve' && decision !== 'reject') {
        throw new HttpError(400, 'decision must be approve or reject');
      }
      const application = await this.clubs.decideApplication(
        actorId,
        req.params.clubId,
        req.params.applicationId,
        decision,
        { requestId: req.auditContext?.requestId ?? req.requestId },
      );
      res.json({ success: true, data: application });
    } catch (error) {
      next(error);
    }
  }

  async changeRole(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const { role } = this.requireBodyObject(req) as { role?: unknown };
      if (typeof role !== 'string' || !Object.values(ClubRole).includes(role as ClubRole)) {
        throw new HttpError(400, 'Invalid club role');
      }
      const membership = await this.clubs.changeMemberRole(
        actorId,
        req.params.clubId,
        req.params.memberId,
        role as ClubRole,
        { requestId: req.auditContext?.requestId ?? req.requestId },
      );
      res.json({ success: true, data: membership });
    } catch (error) {
      next(error);
    }
  }

  async lifecycle(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const { status } = this.requireBodyObject(req) as { status?: unknown };
      if (typeof status !== 'string' || !Object.values(ClubStatus).includes(status as ClubStatus)) {
        throw new HttpError(400, 'Invalid club lifecycle state');
      }
      const club = await this.clubs.updateLifecycle(
        actorId,
        req.user?.role ?? '',
        req.params.clubId,
        status as ClubStatus,
        { requestId: req.auditContext?.requestId ?? req.requestId },
      );
      res.json({ success: true, data: club });
    } catch (error) {
      next(error);
    }
  }

  async transfer(req: Request, res: Response, next: NextFunction) {
    try {
      const actorId = req.user?.id;
      if (!actorId) throw new HttpError(401, 'Authentication required');
      const { newOwnerId } = this.requireBodyObject(req) as { newOwnerId?: unknown };
      if (typeof newOwnerId !== 'string' || !newOwnerId.trim()) {
        throw new HttpError(400, 'newOwnerId is required');
      }
      const transfer = await this.clubs.transferOwnership(
        actorId,
        req.params.clubId,
        newOwnerId,
        { requestId: req.auditContext?.requestId ?? req.requestId },
      );
      res.json({ success: true, data: transfer });
    } catch (error) {
      next(error);
    }
  }

  private queryInteger(value: unknown, name: string): number {
    if (typeof value !== 'string' || !/^\d+$/.test(value)) {
      throw new HttpError(400, `${name} must be a non-negative integer`);
    }
    const parsed = Number(value);
    if (!Number.isSafeInteger(parsed)) {
      throw new HttpError(400, `${name} must be a safe integer`);
    }
    return parsed;
  }

  private requireBodyObject(req: Request): Record<string, unknown> {
    if (typeof req.body !== 'object' || req.body === null || Array.isArray(req.body)) {
      throw new HttpError(400, 'Request body must be a JSON object');
    }
    return req.body as Record<string, unknown>;
  }
}

export default new ClubController(new ClubService());
