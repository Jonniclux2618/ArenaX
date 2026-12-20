export type ClubRole = "OWNER" | "ADMIN" | "MEMBER";

export interface ClubSummary {
  id: string;
  name: string;
  slug: string;
  description: string | null;
  publishedAt: string | null;
  role: ClubRole;
  status: "ACTIVE" | "PENDING";
}

export interface ClubOnboarding {
  club: {
    id: string;
    name: string;
    slug: string;
    description: string | null;
    rules: string | null;
    safetySettings: {
      visibility: "PUBLIC" | "INVITE_ONLY";
      requireApproval: boolean;
    };
    publishedAt: string | null;
  };
  role: ClubRole;
  checklist: {
    steps: Array<{
      key: "profile" | "rules" | "safety";
      label: string;
      requiredToPublish: boolean;
      complete: boolean;
      recommendation: string;
    }>;
    canPublish: boolean;
  };
}

export interface ClubParticipationReport {
  suppressed: boolean;
  reason?: "MINIMUM_COHORT_NOT_MET";
  minimumCohortSize?: number;
  periodDays: 7 | 30 | 90;
  participatingMembers?: number;
  finalizedMatches?: number;
  participations?: number;
  outcomes?: { wins: number; losses: number; draws: number };
}

export interface ClubRecoveryRequest {
  id: string;
  requestedById: string;
  reason: string;
  status: "PENDING" | "REJECTED" | "COMPLETED";
  contested: boolean;
  coolingUntil: string;
  completedAt: string | null;
  createdAt: string;
  requestedBy: { id: string; username: string };
  reviews: Array<{
    reviewerId: string;
    decision: "APPROVE" | "REJECT";
    createdAt: string;
  }>;
}

export interface ClubPendingMembership {
  id: string;
  userId: string;
  createdAt: string;
  user: { id: string; username: string };
}

export interface InvitationPreview {
  target:
    | { kind: "club"; id: string; name: string; slug: string }
    | { kind: "event"; id: string; name: string };
  expiresAt: string;
  remainingUses: number;
}

export interface InvitationAcceptance {
  alreadyMember: boolean;
  pendingApproval?: boolean;
  target:
    | { kind: "club"; id: string; slug: string }
    | { kind: "event"; id: string };
  redirectPath?: string;
}
