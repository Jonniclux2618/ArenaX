export type MilestoneVisibility = 'public' | 'friends' | 'private';

export interface ProgressionMilestone {
  id: string;
  ownerId: string;
  title: string;
  achievedAt: string;
  visibility?: MilestoneVisibility;
}

export interface MilestoneVisibilityPreferences {
  defaultVisibility: MilestoneVisibility;
  overrides?: Record<string, MilestoneVisibility>;
}

export interface MilestoneViewerContext {
  viewerId: string | null;
  isFriend: boolean;
}

export function resolveMilestoneVisibility(
  milestone: ProgressionMilestone,
  prefs: MilestoneVisibilityPreferences,
): MilestoneVisibility {
  return prefs.overrides?.[milestone.id] ?? milestone.visibility ?? prefs.defaultVisibility;
}

export function canViewMilestone(
  milestone: ProgressionMilestone,
  prefs: MilestoneVisibilityPreferences,
  viewer: MilestoneViewerContext,
): boolean {
  if (viewer.viewerId && viewer.viewerId === milestone.ownerId) {
    return true;
  }
  const effective = resolveMilestoneVisibility(milestone, prefs);
  if (effective === 'public') return true;
  if (effective === 'friends') return viewer.viewerId !== null && viewer.isFriend;
  return false;
}

export function filterVisibleMilestones(
  milestones: readonly ProgressionMilestone[],
  prefs: MilestoneVisibilityPreferences,
  viewer: MilestoneViewerContext,
): ProgressionMilestone[] {
  return milestones.filter((m) => canViewMilestone(m, prefs, viewer));
}
