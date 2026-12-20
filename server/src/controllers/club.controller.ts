import { Request, Response, NextFunction } from 'express';
import { z } from 'zod';
import { ClubRecoveryDecision } from '@prisma/client';
import { defaultClubService } from '../services/club.service';
import { HttpError } from '../utils/http-error';

const createClubSchema = z.object({
  name: z.string().trim().min(2).max(60),
}).strict();

const onboardingSchema = z.object({
  name: z.string().trim().min(2).max(60).optional(),
  description: z.string().max(500).nullable().optional(),
  rules: z.string().max(5000).nullable().optional(),
  safetySettings: z.object({
    visibility: z.enum(['PUBLIC', 'INVITE_ONLY']).optional(),
    requireApproval: z.boolean().optional(),
  }).strict().optional(),
  completedSteps: z.object({
    profile: z.boolean().optional(),
    rules: z.boolean().optional(),
    safety: z.boolean().optional(),
  }).strict().optional(),
}).strict();
const recoveryRequestSchema = z.object({
  reason: z.string().trim().min(10).max(500),
}).strict();
const reviewSchema = z.object({
  decision: z.nativeEnum(ClubRecoveryDecision),
  reason: z.string().max(500).optional(),
}).strict();
const membershipReviewSchema = z.object({ approve: z.boolean() }).strict();

const parse = <T>(schema: z.ZodSchema<T>, value: unknown): T => {
  const result = schema.safeParse(value);
  if (!result.success) {
    throw new HttpError(400, result.error.issues[0]?.message ?? 'Invalid request');
  }
  return result.data;
};

const actorId = (req: Request): string => {
  if (!req.user?.id) throw new HttpError(401, 'Authentication required');
  return req.user.id;
};

const respond = async (
  operation: () => Promise<unknown>,
  res: Response,
  next: NextFunction,
  status = 200,
) => {
  try {
    res.status(status).json({ data: await operation() });
  } catch (error) {
    next(error);
  }
};

export class ClubController {
  constructor(private readonly service = defaultClubService) {}

  createClub = (req: Request, res: Response, next: NextFunction) =>
    respond(() => this.service.createClub(actorId(req), parse(createClubSchema, req.body).name), res, next, 201);

  getMyClubs = (req: Request, res: Response, next: NextFunction) =>
    respond(() => this.service.getMyClubs(actorId(req)), res, next);

  getOnboarding = (req: Request, res: Response, next: NextFunction) =>
    respond(() => this.service.getOnboarding(req.params.clubId, actorId(req)), res, next);

  updateOnboarding = (req: Request, res: Response, next: NextFunction) =>
    respond(
      () => this.service.updateOnboarding(req.params.clubId, actorId(req), parse(onboardingSchema, req.body)),
      res,
      next,
    );

  publishClub = (req: Request, res: Response, next: NextFunction) =>
    respond(() => this.service.publishClub(req.params.clubId, actorId(req)), res, next);

  listPendingMemberships = (req: Request, res: Response, next: NextFunction) =>
    respond(() => this.service.listPendingMemberships(req.params.clubId, actorId(req)), res, next);

  reviewMembership = (req: Request, res: Response, next: NextFunction) =>
    respond(() => {
      const { approve } = parse(membershipReviewSchema, req.body);
      return this.service.reviewMembership(
        req.params.clubId,
        actorId(req),
        req.params.userId,
        approve,
      );
    }, res, next);

  getParticipationReport = (req: Request, res: Response, next: NextFunction) => {
    const rawDays = req.query.days;
    const days = rawDays === undefined ? 30 : Number(rawDays);
    if (days !== 7 && days !== 30 && days !== 90) {
      next(new HttpError(400, 'Report period must be 7, 30, or 90 days'));
      return;
    }
    return respond(
      () => this.service.getParticipationReport(req.params.clubId, actorId(req), days),
      res,
      next,
    );
  };

  requestRecovery = (req: Request, res: Response, next: NextFunction) =>
    respond(
      () => this.service.requestRecovery(
        req.params.clubId,
        actorId(req),
        parse(recoveryRequestSchema, req.body).reason,
      ),
      res,
      next,
      201,
    );

  listRecoveryRequests = (req: Request, res: Response, next: NextFunction) =>
    respond(() => this.service.listRecoveryRequests(req.params.clubId, actorId(req)), res, next);

  reviewRecovery = (req: Request, res: Response, next: NextFunction) =>
    respond(
      () => {
        const body = parse(reviewSchema, req.body);
        return this.service.reviewRecovery(
          req.params.clubId,
          req.params.requestId,
          actorId(req),
          body.decision,
          body.reason,
        );
      },
      res,
      next,
    );

  completeRecovery = (req: Request, res: Response, next: NextFunction) =>
    respond(
      () => this.service.completeRecovery(req.params.clubId, req.params.requestId, actorId(req)),
      res,
      next,
    );
}

export const defaultClubController = new ClubController();
