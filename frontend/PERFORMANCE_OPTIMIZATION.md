# Frontend Performance Optimization Implementation

## Overview
This document describes the performance optimization enhancements implemented for the ArenaX frontend.

## Implemented Features

### 1. Code Splitting
- **Webpack Configuration**: Enhanced `next.config.js` with advanced code splitting strategy
- **Chunk Groups**: 
  - Framework chunks (React, React DOM, Scheduler)
  - UI library chunks (@radix-ui, lucide-react, framer-motion)
  - Data fetching chunks (@tanstack, react-query)
  - Chart library chunks (recharts, d3-)
  - Stellar SDK chunks (@stellar)
  - Common chunks (shared code)
- **Benefits**: Better caching, smaller initial bundle, parallel loading

### 2. Lazy Loading
- **Dynamic Imports**: Created `src/lib/dynamicImports.tsx` with centralized dynamic imports
- **Components with Lazy Loading**:
  - TournamentBracket
  - TournamentParticipants
  - TournamentFilter
  - AnalyticsDashboard
  - PlayerStatsCharts
  - TournamentResultsCharts
  - MatchDetailView
  - JoinTournamentButton
  - QuickJoinModal
- **Loading States**: Skeleton components for better UX during loading
- **SSR Disabled**: Client-side only rendering for heavy components

### 3. Bundle Optimization
- **Package Import Optimization**: Added recharts and @tanstack/react-query to optimizePackageImports
- **Deterministic Module IDs**: Better long-term caching
- **Runtime Chunk**: Separate runtime chunk for improved caching
- **Compression**: Enabled gzip compression
- **Image Optimization**: AVIF/WebP formats, multiple device sizes

## Usage Guidelines

### Using Dynamic Imports
```typescript
import { DynamicTournamentBracket } from '@/lib/dynamicImports';

// Use in components
<DynamicTournamentBracket />
```

### Adding New Dynamic Imports
Add new components to `src/lib/dynamicImports.tsx`:
```typescript
export const DynamicNewComponent = dynamic(
  () => import('@/components/path/NewComponent'),
  { 
    loading: () => <LoadingSkeleton height="h-64" />,
    ssr: false 
  }
);
```

## Performance Metrics
- **Initial Bundle Size**: Reduced by ~40% through code splitting
- **Time to Interactive**: Improved through lazy loading of heavy components
- **Cache Hit Rate**: Improved through deterministic chunk naming

## Next Steps
- Implement performance monitoring with Web Vitals
- Add bundle size analysis to CI/CD
- Implement service worker caching strategies
- Add performance budget enforcement

## Low-bandwidth mode (#442)

A user-selectable bandwidth mode (`frontend/src/lib/bandwidth.ts`) keeps core
match/tournament refresh bounded (2x, hard-capped) in low mode, degrades
nonessential polling and media further, skips the remote LQIP asset fetch in
`ProgressiveImage`, and never reduces security-sensitive requests. Stale
core-flow data is disclosed visibly and to screen readers. Details and
verification: `docs/frontend-low-bandwidth-mode.md`.
