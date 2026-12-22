import { Router } from 'express';
import {
  acceptInvitation,
  createInvitation,
  previewInvitation,
  revokeInvitation,
} from '../controllers/invitation.controller';
import { authenticateJWT } from '../middleware/auth.middleware';
import { paymentRateLimiter, publicRateLimiter } from '../middleware/rate-limit.middleware';

const router = Router();

router.post('/preview', publicRateLimiter, previewInvitation);
router.post('/accept', authenticateJWT, paymentRateLimiter, acceptInvitation);
router.post('/', authenticateJWT, paymentRateLimiter, createInvitation);
router.delete('/:id', authenticateJWT, paymentRateLimiter, revokeInvitation);

export default router;
