import { Router } from 'express';
import clubController from '../controllers/club.controller';
import { authenticateJWT, optionalAuthenticateJWT, restrictTo } from '../middleware/auth.middleware';
import { publicRateLimiter } from '../middleware/rate-limit.middleware';

const router: Router = Router();

router.get('/', publicRateLimiter, clubController.list.bind(clubController));
router.get(
  '/review-queue',
  authenticateJWT,
  restrictTo('ADMIN', 'MODERATOR'),
  clubController.listPendingReview.bind(clubController),
);
router.post('/', authenticateJWT, publicRateLimiter, clubController.create.bind(clubController));
router.get('/:clubId/applications', authenticateJWT, clubController.listApplications.bind(clubController));
router.get('/:clubId/membership/me', optionalAuthenticateJWT, clubController.membershipState.bind(clubController));
router.post('/:clubId/applications', authenticateJWT, publicRateLimiter, clubController.apply.bind(clubController));
router.delete('/:clubId/applications/me', authenticateJWT, clubController.withdraw.bind(clubController));
router.delete('/:clubId/members/me', authenticateJWT, clubController.leave.bind(clubController));
router.patch('/:clubId/applications/:applicationId', authenticateJWT, clubController.decideApplication.bind(clubController));
router.patch('/:clubId/members/:memberId/role', authenticateJWT, clubController.changeRole.bind(clubController));
router.patch('/:clubId/lifecycle', authenticateJWT, clubController.lifecycle.bind(clubController));
router.post('/:clubId/transfer', authenticateJWT, clubController.transfer.bind(clubController));
router.get('/:slug', publicRateLimiter, clubController.get.bind(clubController));

export default router;
