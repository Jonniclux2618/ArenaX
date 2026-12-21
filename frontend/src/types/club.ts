export interface Club {
  id: string;
  slug: string;
  name: string;
  description: string;
  gameId: string;
  owner: { username: string };
  memberCount: number;
  maxMembers: number;
  isRecruiting: boolean;
  minRating: number | null;
  maxRating: number | null;
}

export interface ClubFilters {
  search?: string;
  gameId?: string;
  rating?: number;
  recruitingOnly?: boolean;
}

export interface ClubApplication {
  id: string;
  status: "PENDING" | "ACTIVE" | "REJECTED" | "WITHDRAWN" | "REMOVED";
}

export interface ClubMembershipState {
  id?: string;
  role?: "OWNER" | "ADMIN" | "MODERATOR" | "MEMBER";
  status: "NONE" | ClubApplication["status"];
}
