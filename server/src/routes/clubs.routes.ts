import { Router } from 'express';
import { defaultClubController } from '../controllers/club.controller';
import { authenticateJWT } from '../middleware/auth.middleware';
import { paymentRateLimiter, publicRateLimiter } from '../middleware/rate-limit.middleware';

const router = Router();

router.post('/', authenticateJWT, paymentRateLimiter, defaultClubController.createClub);
router.get('/mine', authenticateJWT, publicRateLimiter, defaultClubController.getMyClubs);
router.get('/:clubId/onboarding', authenticateJWT, publicRateLimiter, defaultClubController.getOnboarding);
router.patch('/:clubId/onboarding', authenticateJWT, paymentRateLimiter, defaultClubController.updateOnboarding);
router.post('/:clubId/publish', authenticateJWT, paymentRateLimiter, defaultClubController.publishClub);
router.get('/:clubId/memberships/pending', authenticateJWT, publicRateLimiter, defaultClubController.listPendingMemberships);
router.post('/:clubId/memberships/:userId/review', authenticateJWT, paymentRateLimiter, defaultClubController.reviewMembership);
router.get('/:clubId/reports/participation', authenticateJWT, publicRateLimiter, defaultClubController.getParticipationReport);
router.post('/:clubId/recovery-requests', authenticateJWT, paymentRateLimiter, defaultClubController.requestRecovery);
router.get('/:clubId/recovery-requests', authenticateJWT, publicRateLimiter, defaultClubController.listRecoveryRequests);
router.post('/:clubId/recovery-requests/:requestId/reviews', authenticateJWT, paymentRateLimiter, defaultClubController.reviewRecovery);
router.post('/:clubId/recovery-requests/:requestId/complete', authenticateJWT, paymentRateLimiter, defaultClubController.completeRecovery);

export default router;
