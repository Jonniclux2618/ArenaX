CREATE TYPE "ClubMembershipRole" AS ENUM ('OWNER', 'ADMIN', 'MEMBER');
CREATE TYPE "ClubMembershipStatus" AS ENUM ('PENDING', 'ACTIVE', 'SUSPENDED', 'LEFT');
CREATE TYPE "InvitationTargetType" AS ENUM ('CLUB', 'TOURNAMENT');
CREATE TYPE "ClubRecoveryStatus" AS ENUM ('PENDING', 'REJECTED', 'COMPLETED');
CREATE TYPE "ClubRecoveryDecision" AS ENUM ('APPROVE', 'REJECT');

CREATE TABLE "Club" (
    "id" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "slug" TEXT NOT NULL,
    "description" TEXT,
    "rules" TEXT,
    "safetySettings" JSONB NOT NULL DEFAULT '{"visibility":"INVITE_ONLY","requireApproval":true}',
    "onboardingProgress" JSONB NOT NULL DEFAULT '{"profile":false,"rules":false,"safety":false}',
    "ownerId" TEXT,
    "ownerLastActivityAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "publishedAt" TIMESTAMP(3),
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,
    CONSTRAINT "Club_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "ClubMembership" (
    "id" TEXT NOT NULL,
    "clubId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "role" "ClubMembershipRole" NOT NULL DEFAULT 'MEMBER',
    "status" "ClubMembershipStatus" NOT NULL DEFAULT 'ACTIVE',
    "joinedAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,
    CONSTRAINT "ClubMembership_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "InvitationLink" (
    "id" TEXT NOT NULL,
    "targetType" "InvitationTargetType" NOT NULL,
    "clubId" TEXT,
    "tournamentId" TEXT,
    "createdById" TEXT NOT NULL,
    "tokenHash" TEXT NOT NULL,
    "expiresAt" TIMESTAMP(3) NOT NULL,
    "maxUses" INTEGER NOT NULL,
    "uses" INTEGER NOT NULL DEFAULT 0,
    "revokedAt" TIMESTAMP(3),
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,
    CONSTRAINT "InvitationLink_pkey" PRIMARY KEY ("id"),
    CONSTRAINT "InvitationLink_target_check" CHECK (
        ("targetType" = 'CLUB' AND "clubId" IS NOT NULL AND "tournamentId" IS NULL)
        OR ("targetType" = 'TOURNAMENT' AND "clubId" IS NULL AND "tournamentId" IS NOT NULL)
    ),
    CONSTRAINT "InvitationLink_use_limit_check" CHECK ("maxUses" > 0 AND "uses" >= 0 AND "uses" <= "maxUses")
);

CREATE TABLE "ClubRecoveryRequest" (
    "id" TEXT NOT NULL,
    "clubId" TEXT NOT NULL,
    "requestedById" TEXT NOT NULL,
    "reason" TEXT NOT NULL,
    "status" "ClubRecoveryStatus" NOT NULL DEFAULT 'PENDING',
    "contested" BOOLEAN NOT NULL DEFAULT false,
    "ownerActivityAt" TIMESTAMP(3) NOT NULL,
    "coolingUntil" TIMESTAMP(3) NOT NULL,
    "completedAt" TIMESTAMP(3),
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,
    CONSTRAINT "ClubRecoveryRequest_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "InvitationRedemption" (
    "id" TEXT NOT NULL,
    "invitationId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "acceptedAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "InvitationRedemption_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "ClubRecoveryReview" (
    "id" TEXT NOT NULL,
    "requestId" TEXT NOT NULL,
    "reviewerId" TEXT NOT NULL,
    "decision" "ClubRecoveryDecision" NOT NULL,
    "reason" TEXT,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "ClubRecoveryReview_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "ClubAuditEvent" (
    "id" TEXT NOT NULL,
    "clubId" TEXT NOT NULL,
    "actorId" TEXT,
    "eventType" TEXT NOT NULL,
    "details" JSONB NOT NULL DEFAULT '{}',
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "ClubAuditEvent_pkey" PRIMARY KEY ("id")
);

CREATE UNIQUE INDEX "Club_slug_key" ON "Club"("slug");
CREATE INDEX "Club_ownerId_idx" ON "Club"("ownerId");
CREATE INDEX "Club_publishedAt_idx" ON "Club"("publishedAt");
CREATE UNIQUE INDEX "ClubMembership_clubId_userId_key" ON "ClubMembership"("clubId", "userId");
CREATE INDEX "ClubMembership_userId_status_idx" ON "ClubMembership"("userId", "status");
CREATE INDEX "ClubMembership_clubId_status_idx" ON "ClubMembership"("clubId", "status");
CREATE INDEX "Match_playerAId_status_endedAt_idx" ON "Match"("playerAId", "status", "endedAt");
CREATE INDEX "Match_playerBId_status_endedAt_idx" ON "Match"("playerBId", "status", "endedAt");
CREATE INDEX "Match_status_endedAt_idx" ON "Match"("status", "endedAt");
CREATE UNIQUE INDEX "InvitationLink_tokenHash_key" ON "InvitationLink"("tokenHash");
CREATE INDEX "InvitationLink_clubId_idx" ON "InvitationLink"("clubId");
CREATE INDEX "InvitationLink_tournamentId_idx" ON "InvitationLink"("tournamentId");
CREATE INDEX "InvitationLink_expiresAt_idx" ON "InvitationLink"("expiresAt");
CREATE UNIQUE INDEX "InvitationRedemption_invitationId_userId_key" ON "InvitationRedemption"("invitationId", "userId");
CREATE INDEX "InvitationRedemption_userId_acceptedAt_idx" ON "InvitationRedemption"("userId", "acceptedAt");
CREATE INDEX "ClubRecoveryRequest_clubId_status_idx" ON "ClubRecoveryRequest"("clubId", "status");
CREATE INDEX "ClubRecoveryRequest_requestedById_idx" ON "ClubRecoveryRequest"("requestedById");
CREATE INDEX "ClubRecoveryRequest_coolingUntil_idx" ON "ClubRecoveryRequest"("coolingUntil");
CREATE UNIQUE INDEX "ClubRecoveryReview_requestId_reviewerId_key" ON "ClubRecoveryReview"("requestId", "reviewerId");
CREATE INDEX "ClubRecoveryReview_reviewerId_idx" ON "ClubRecoveryReview"("reviewerId");
CREATE INDEX "ClubAuditEvent_clubId_createdAt_idx" ON "ClubAuditEvent"("clubId", "createdAt");
CREATE INDEX "ClubAuditEvent_eventType_createdAt_idx" ON "ClubAuditEvent"("eventType", "createdAt");

ALTER TABLE "Club" ADD CONSTRAINT "Club_ownerId_fkey"
    FOREIGN KEY ("ownerId") REFERENCES "User"("id") ON DELETE SET NULL ON UPDATE CASCADE;
ALTER TABLE "ClubMembership" ADD CONSTRAINT "ClubMembership_clubId_fkey"
    FOREIGN KEY ("clubId") REFERENCES "Club"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubMembership" ADD CONSTRAINT "ClubMembership_userId_fkey"
    FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "InvitationLink" ADD CONSTRAINT "InvitationLink_clubId_fkey"
    FOREIGN KEY ("clubId") REFERENCES "Club"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "InvitationLink" ADD CONSTRAINT "InvitationLink_tournamentId_fkey"
    FOREIGN KEY ("tournamentId") REFERENCES "Tournament"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "InvitationLink" ADD CONSTRAINT "InvitationLink_createdById_fkey"
    FOREIGN KEY ("createdById") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "InvitationRedemption" ADD CONSTRAINT "InvitationRedemption_invitationId_fkey"
    FOREIGN KEY ("invitationId") REFERENCES "InvitationLink"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "InvitationRedemption" ADD CONSTRAINT "InvitationRedemption_userId_fkey"
    FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubRecoveryRequest" ADD CONSTRAINT "ClubRecoveryRequest_clubId_fkey"
    FOREIGN KEY ("clubId") REFERENCES "Club"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubRecoveryRequest" ADD CONSTRAINT "ClubRecoveryRequest_requestedById_fkey"
    FOREIGN KEY ("requestedById") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubRecoveryReview" ADD CONSTRAINT "ClubRecoveryReview_requestId_fkey"
    FOREIGN KEY ("requestId") REFERENCES "ClubRecoveryRequest"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubRecoveryReview" ADD CONSTRAINT "ClubRecoveryReview_reviewerId_fkey"
    FOREIGN KEY ("reviewerId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubAuditEvent" ADD CONSTRAINT "ClubAuditEvent_clubId_fkey"
    FOREIGN KEY ("clubId") REFERENCES "Club"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubAuditEvent" ADD CONSTRAINT "ClubAuditEvent_actorId_fkey"
    FOREIGN KEY ("actorId") REFERENCES "User"("id") ON DELETE SET NULL ON UPDATE CASCADE;
