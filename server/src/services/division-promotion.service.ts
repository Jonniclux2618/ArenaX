export interface DivisionStanding {
  playerId: string;
  points: number;
}

export interface PromotionOutcome {
  promoted: string[];
  retained: string[];
  relegated: string[];
}

export function evaluateDivisionPromotion(
  standings: readonly DivisionStanding[],
  promoteCount: number = 2,
  relegateCount: number = 2,
): PromotionOutcome {
  const sorted = [...standings].sort((a, b) => b.points - a.points || a.playerId.localeCompare(b.playerId));
  const ids = sorted.map((s) => s.playerId);
  const p = Math.min(promoteCount, ids.length);
  const r = Math.min(relegateCount, Math.max(0, ids.length - p));
  return {
    promoted: ids.slice(0, p),
    retained: ids.slice(p, ids.length - r),
    relegated: ids.slice(ids.length - r),
  };
}
