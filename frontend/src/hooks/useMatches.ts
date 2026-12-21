import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '@/lib/api'
import { MatchWithPlayers, MatchDetail, MatchFilters, ReportScoreRequest } from '@/types/match'
import type { MatchHubDetails } from '@/types/match'

export interface UseMatchOptions {
  /**
   * Bounded refresh interval (#442). When provided, the match query keeps
   * polling the authoritative status at that cadence — used by the
   * low-bandwidth mode as a bounded fallback refresh for core flows.
   */
  refetchIntervalMs?: number | false
}

// Fetch a single match
export const useMatch = (matchId: string, options: UseMatchOptions = {}) => {
  return useQuery({
    queryKey: ['match', matchId],
    queryFn: async () => {
      const data = await api.getMatch(matchId)
      return data as (MatchWithPlayers & Partial<MatchDetail> & Partial<MatchHubDetails>)
    },
    enabled: !!matchId,
    refetchInterval: options.refetchIntervalMs ?? false,
    refetchIntervalInBackground: false,
  })
}

// Fetch all matches with filters
export const useMatches = (filters?: MatchFilters) => {
  return useQuery({
    queryKey: ['matches', filters],
    queryFn: async () => {
      const data = await api.getMatches(filters)
      return data as MatchWithPlayers[]
    },
  })
}

// Report match score
export const useReportMatchScore = () => {
  const queryClient = useQueryClient()
  
  return useMutation({
    mutationFn: async ({ id, result }: { id: string; result: ReportScoreRequest }) => {
      return await api.reportMatchScore(id, result)
    },
    onSuccess: (_, { id }) => {
      queryClient.invalidateQueries({ queryKey: ['match', id] })
    },
  })
}
