import { Request, Response, NextFunction } from 'express';
import { InvitationTargetType } from '@prisma/client';
import { z } from 'zod';
import { ClubService } from '../services/club.service';
import { HttpError } from '../utils/http-error';

const createSchema = z.object({
  targetType: z.nativeEnum(InvitationTargetType),
  targetId: z.string().uuid(),
  expiresInHours: z.number().int().min(1).max(720).optional(),
  maxUses: z.number().int().min(1).max(1000).optional(),
}).strict();

const tokenSchema = z.object({ token: z.string().min(40).max(50) }).strict();
const service = new ClubService();

const actorId = (req: Request): string => {
  if (!req.user?.id) throw new HttpError(401, 'Authentication required');
  return req.user.id;
};

const parse = <T>(schema: z.ZodSchema<T>, value: unknown): T => {
  const result = schema.safeParse(value);
  if (!result.success) {
    throw new HttpError(400, result.error.issues[0]?.message ?? 'Invalid request');
  }
  return result.data;
};

export const createInvitation = async (req: Request, res: Response, next: NextFunction) => {
  try {
    const body = parse(createSchema, req.body);
    const invitation = await service.createInvitationLink(
      actorId(req),
      body.targetType,
      body.targetId,
      { expiresInHours: body.expiresInHours, maxUses: body.maxUses },
    );
    res.status(201).json({ data: invitation });
  } catch (error) {
    next(error);
  }
};

export const revokeInvitation = async (req: Request, res: Response, next: NextFunction) => {
  try {
    res.json({ data: await service.revokeInvitationLink(actorId(req), req.params.id) });
  } catch (error) {
    next(error);
  }
};

export const previewInvitation = async (req: Request, res: Response, next: NextFunction) => {
  try {
    const { token } = parse(tokenSchema, req.body);
    res.json({ data: await service.previewInvitation(token) });
  } catch (error) {
    next(error);
  }
};

export const acceptInvitation = async (req: Request, res: Response, next: NextFunction) => {
  try {
    const { token } = parse(tokenSchema, req.body);
    res.json({ data: await service.acceptInvitation(token, actorId(req)) });
  } catch (error) {
    next(error);
  }
};
