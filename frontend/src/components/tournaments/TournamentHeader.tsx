"use client";

import React from "react";
import Image from "next/image";
import { Tournament, TournamentStatus } from "@/types/tournament";
import { getTournamentBannerUrl } from "@/lib/tournamentImageSizes";
import { Card } from "@/components/ui/Card";
import { Trophy, Users, Calendar, Zap, Circle, CheckCircle2, XCircle, PlayCircle, Lock, WifiOff } from "lucide-react";
import { TournamentShareButton } from "@/components/tournaments/TournamentShareButton";
import { EventTime } from "@/components/common/EventTime";
import { LiveStatusAnnouncer } from "@/components/common/LiveStatusAnnouncer";
import { describeDataFreshness } from "@/lib/bandwidth";
import { statusTransitionMessage, urgentStatusMessage } from "@/lib/liveAnnouncements";

interface TournamentHeaderProps {
  tournament: Tournament;
  bannerSizes: string;
  /**
   * Epoch ms of the last authoritative tournament sync (#442). When provided,
   * the header discloses stale status data instead of showing silent cache.
   */
  lastSyncedAt?: number | null;
  /** Bounded refresh mode used for stale-data thresholds (#442). */
  bandwidthMode?: "standard" | "low";
}

const statusConfig: Record<
  TournamentStatus,
  { label: string; color: string; bgColor: string; Icon: React.ComponentType<{ className?: string }>; shapeClass: string }
> = {
  draft: { label: "Draft", color: "text-gray-700 dark:text-gray-200", bgColor: "bg-muted dark:bg-surface", Icon: Circle, shapeClass: "rounded-md border border-dashed border-current" },
  registration_open: { label: "Registration Open", color: "text-green-800 dark:text-green-200", bgColor: "bg-success-muted dark:bg-success-muted", Icon: CheckCircle2, shapeClass: "rounded-full border border-current" },
  registration_closed: { label: "Registration Closed", color: "text-orange-800 dark:text-orange-200", bgColor: "bg-orange-100 dark:bg-orange-900", Icon: Lock, shapeClass: "rounded-md border border-current" },
  in_progress: { label: "Ongoing", color: "text-blue-800 dark:text-blue-200", bgColor: "bg-blue-100 dark:bg-info-muted", Icon: PlayCircle, shapeClass: "rounded-full border border-current" },
  completed: { label: "Completed", color: "text-purple-800 dark:text-purple-200", bgColor: "bg-purple-100 dark:bg-purple-900", Icon: Trophy, shapeClass: "rounded-md border border-current" },
  cancelled: { label: "Cancelled", color: "text-red-800 dark:text-red-200", bgColor: "bg-destructive/10 dark:bg-destructive/20", Icon: XCircle, shapeClass: "rounded-md border border-current" },
};

export function TournamentHeader({ tournament, bannerSizes, lastSyncedAt = null, bandwidthMode = "standard" }: TournamentHeaderProps) {
  const status = statusConfig[tournament.status];
  const startDate = new Date(tournament.startTime);
  const participantPercentage = Math.round(
    (tournament.currentParticipants / tournament.maxParticipants) * 100,
  );
  const isFull = tournament.currentParticipants >= tournament.maxParticipants;

  const safeStart = !Number.isNaN(startDate.getTime());

  // #442: bounded staleness disclosure for tournament status data.
  const tournamentFreshness = describeDataFreshness(
    "tournament_status",
    lastSyncedAt,
    bandwidthMode,
  );

  return (
    <Card className="border-0 shadow-none p-0 overflow-hidden">
      {/* #443: rate-aware live announcements for tournament transitions. */}
      <LiveStatusAnnouncer
        domain="tournament"
        politeMessage={statusTransitionMessage("tournament", tournament.status)}
        assertiveMessage={
          tournament.status === "cancelled"
            ? urgentStatusMessage("tournament", tournament.status)
            : undefined
        }
        stale={tournamentFreshness.isStale ? tournamentFreshness : null}
      />
      {tournamentFreshness.isStale ? (
        <div
          role="status"
          data-testid="tournament-stale-notice"
          className="flex items-center gap-2 rounded-xl border border-amber-300 bg-amber-50 px-4 py-3 text-sm text-amber-900"
        >
          <WifiOff className="h-4 w-4" aria-hidden="true" />
          <span>{tournamentFreshness.label}</span>
        </div>
      ) : null}
      <div className="relative h-44 w-full md:h-56 bg-muted">
        <Image
          src={getTournamentBannerUrl(tournament.id)}
          alt={`${tournament.name} banner`}
          fill
          sizes={bannerSizes}
          className="object-cover"
          priority
        />
        <div className="absolute inset-0 bg-gradient-to-t from-background/90 via-background/40 to-transparent" />
      </div>
      {/* Header Background */}
      <div className="border-b p-6 md:p-8">
        <div className="space-y-4">
          {/* Status Badge */}
          <div className="flex items-center gap-3">
            <span
              className={`inline-flex items-center gap-2 px-4 py-2 text-sm font-medium ${status.bgColor} ${status.color} ${status.shapeClass}`}
              aria-label={`Status: ${status.label}`}
              data-status={tournament.status}
            >
              <status.Icon className="h-4 w-4" aria-hidden="true" />
              <span>{status.label}</span>
            </span>
            {/* Share win button — only shown for completed tournaments (#897) */}
            {tournament.status === "completed" && (
              <TournamentShareButton
                tournament={tournament}
                variant="icon"
              />
            )}
            {user?.id === tournament.createdBy && (
              <TournamentInvitationButton tournamentId={tournament.id} />
            )}
          </div>

          {/* Title and Game Type */}
          <div>
            <h1 className="text-3xl md:text-4xl font-bold text-foreground mb-2">
              {tournament.name}
            </h1>
            <p className="text-lg text-muted-foreground">
              {tournament.gameType}
            </p>
          </div>

          {/* Description */}
          {tournament.description && (
            <p className="text-muted-foreground max-w-2xl">
              {tournament.description}
            </p>
          )}
        </div>
      </div>

      {/* Info Grid */}
      <div className="grid grid-cols-2 md:grid-cols-4 gap-4 p-6 bg-card border-t">
        {/* Prize Pool */}
        <div className="flex items-start gap-3">
          <Trophy className="h-5 w-5 text-amber-500 flex-shrink-0 mt-0.5" />
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground uppercase tracking-wide">
              Prize Pool
            </p>
            <p className="text-lg font-bold text-foreground">
              ${tournament.prizePool.toLocaleString()}
            </p>
          </div>
        </div>

        {/* Entry Fee */}
        <div className="flex items-start gap-3">
          <Zap className="h-5 w-5 text-yellow-500 flex-shrink-0 mt-0.5" />
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground uppercase tracking-wide">
              Entry Fee
            </p>
            <p className="text-lg font-bold text-foreground">
              {tournament.entryFee === 0 ? "Free" : `$${tournament.entryFee}`}
            </p>
          </div>
        </div>

        {/* Start Date */}
        <div className="flex items-start gap-3">
          <Calendar className="h-5 w-5 text-primary flex-shrink-0 mt-0.5" />
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground uppercase tracking-wide">
              Start Date
            </p>
            <p className="text-sm font-semibold text-foreground">
              {safeStart ? <EventTime date={tournament.startTime} mode="date" /> : "TBD"}
            </p>
            <p className="text-xs text-muted-foreground">
              {safeStart ? <EventTime date={tournament.startTime} mode="time" /> : "—"}
            </p>
          </div>
        </div>

        {/* Participants */}
        <div className="flex items-start gap-3">
          <Users className="h-5 w-5 text-success flex-shrink-0 mt-0.5" />
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground uppercase tracking-wide">
              Participants
            </p>
            <p className="text-lg font-bold text-foreground">
              {tournament.currentParticipants}/{tournament.maxParticipants}
            </p>
            <div className="w-full bg-muted dark:bg-surface-raised rounded-full h-1.5 mt-1">
              <div
                className={`h-1.5 rounded-full transition-all ${
                  isFull ? "bg-destructive" : "bg-success"
                }`}
                style={{ width: `${participantPercentage}%` }}
              />
            </div>
          </div>
        </div>
      </div>
    </Card>
  );
}
