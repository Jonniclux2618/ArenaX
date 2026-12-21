CREATE TYPE "ClubStatus" AS ENUM ('PENDING_REVIEW', 'ACTIVE', 'SUSPENDED', 'ARCHIVED');
CREATE TYPE "ClubVisibility" AS ENUM ('PUBLIC', 'PRIVATE');
CREATE TYPE "ClubRole" AS ENUM ('OWNER', 'ADMIN', 'MODERATOR', 'MEMBER');
CREATE TYPE "ClubMembershipStatus" AS ENUM ('PENDING', 'ACTIVE', 'REJECTED', 'WITHDRAWN', 'REMOVED');

CREATE TABLE "Club" (
    "id" TEXT NOT NULL,
    "slug" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "description" TEXT NOT NULL,
    "gameId" TEXT NOT NULL,
    "visibility" "ClubVisibility" NOT NULL DEFAULT 'PUBLIC',
    "status" "ClubStatus" NOT NULL DEFAULT 'PENDING_REVIEW',
    "isRecruiting" BOOLEAN NOT NULL DEFAULT true,
    "minRating" INTEGER,
    "maxRating" INTEGER,
    "maxMembers" INTEGER NOT NULL DEFAULT 50,
    "createRequestKey" TEXT,
    "createRequestHash" TEXT,
    "ownerId" TEXT NOT NULL,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,
    CONSTRAINT "Club_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "ClubMembership" (
    "id" TEXT NOT NULL,
    "clubId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "role" "ClubRole" NOT NULL DEFAULT 'MEMBER',
    "status" "ClubMembershipStatus" NOT NULL DEFAULT 'PENDING',
    "decidedById" TEXT,
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" TIMESTAMP(3) NOT NULL,
    CONSTRAINT "ClubMembership_pkey" PRIMARY KEY ("id")
);

CREATE TABLE "ClubAuditEvent" (
    "id" TEXT NOT NULL,
    "clubId" TEXT NOT NULL,
    "actorId" TEXT,
    "targetUserId" TEXT,
    "action" TEXT NOT NULL,
    "targetId" TEXT,
    "requestId" TEXT,
    "details" JSONB NOT NULL DEFAULT '{}',
    "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "ClubAuditEvent_pkey" PRIMARY KEY ("id")
);

CREATE UNIQUE INDEX "Club_slug_key" ON "Club"("slug");
CREATE INDEX "Club_status_visibility_isRecruiting_idx" ON "Club"("status", "visibility", "isRecruiting");
CREATE INDEX "Club_gameId_status_idx" ON "Club"("gameId", "status");
CREATE INDEX "Club_ownerId_idx" ON "Club"("ownerId");
CREATE UNIQUE INDEX "Club_ownerId_createRequestKey_key" ON "Club"("ownerId", "createRequestKey");
CREATE UNIQUE INDEX "ClubMembership_clubId_userId_key" ON "ClubMembership"("clubId", "userId");
CREATE INDEX "ClubMembership_clubId_status_idx" ON "ClubMembership"("clubId", "status");
CREATE INDEX "ClubMembership_userId_status_idx" ON "ClubMembership"("userId", "status");
CREATE INDEX "ClubAuditEvent_clubId_createdAt_idx" ON "ClubAuditEvent"("clubId", "createdAt");
CREATE INDEX "ClubAuditEvent_actorId_createdAt_idx" ON "ClubAuditEvent"("actorId", "createdAt");
CREATE INDEX "ClubAuditEvent_targetUserId_createdAt_idx" ON "ClubAuditEvent"("targetUserId", "createdAt");

ALTER TABLE "Club" ADD CONSTRAINT "Club_ownerId_fkey"
    FOREIGN KEY ("ownerId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubMembership" ADD CONSTRAINT "ClubMembership_clubId_fkey"
    FOREIGN KEY ("clubId") REFERENCES "Club"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubMembership" ADD CONSTRAINT "ClubMembership_userId_fkey"
    FOREIGN KEY ("userId") REFERENCES "User"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubMembership" ADD CONSTRAINT "ClubMembership_decidedById_fkey"
    FOREIGN KEY ("decidedById") REFERENCES "User"("id") ON DELETE SET NULL ON UPDATE CASCADE;
ALTER TABLE "ClubAuditEvent" ADD CONSTRAINT "ClubAuditEvent_clubId_fkey"
    FOREIGN KEY ("clubId") REFERENCES "Club"("id") ON DELETE CASCADE ON UPDATE CASCADE;
ALTER TABLE "ClubAuditEvent" ADD CONSTRAINT "ClubAuditEvent_actorId_fkey"
    FOREIGN KEY ("actorId") REFERENCES "User"("id") ON DELETE SET NULL ON UPDATE CASCADE;
ALTER TABLE "ClubAuditEvent" ADD CONSTRAINT "ClubAuditEvent_targetUserId_fkey"
    FOREIGN KEY ("targetUserId") REFERENCES "User"("id") ON DELETE SET NULL ON UPDATE CASCADE;
