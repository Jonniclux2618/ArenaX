"use client";

import React, { useEffect, useState, useCallback } from "react";
import { api } from "@/lib/api";
import { ProtectedPage } from "@/components/navigation/ProtectedPage";
import { Card, CardContent, CardHeader, CardTitle, CardDescription, CardFooter } from "@/components/ui/Card";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Tournament, TournamentStatus } from "@/types/tournament";
import { EventTime } from "@/components/common/EventTime";
import { TournamentChangePreviewModal } from "@/components/tournaments/TournamentChangePreviewModal";
import { useTournamentChangePreview } from "@/hooks/useTournamentChangePreview";

const STATUS_COLORS: Record<TournamentStatus, string> = {
  draft: "bg-gray-100 text-gray-700 dark:bg-gray-800 dark:text-gray-300",
  registration_open: "bg-blue-100 text-blue-800 dark:bg-blue-900/30 dark:text-blue-300",
  registration_closed: "bg-yellow-100 text-yellow-800 dark:bg-yellow-900/30 dark:text-yellow-300",
  in_progress: "bg-green-100 text-green-800 dark:bg-green-900/30 dark:text-green-300",
  completed: "bg-purple-100 text-purple-800 dark:bg-purple-900/30 dark:text-purple-300",
  cancelled: "bg-red-100 text-red-800 dark:bg-red-900/30 dark:text-red-300",
};

/** Editable fields surfaced in the organizer edit form. */
interface EditDraft {
  name: string;
  description: string;
  rules: string;
  maxParticipants: number;
  entryFee: number;
  prizePool: number;
}

export default function TournamentManagement() {
  const [tournaments, setTournaments] = useState<Tournament[]>([]);
  const [loading, setLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [filterStatus, setFilterStatus] = useState<TournamentStatus | "all">("all");
  const [actionLoading, setActionLoading] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showCreateModal, setShowCreateModal] = useState(false);

  // ── Edit / preview state ─────────────────────────────────────────────────
  const [editingTournament, setEditingTournament] = useState<Tournament | null>(null);
  const [editDraft, setEditDraft] = useState<EditDraft | null>(null);
  const [showPreviewModal, setShowPreviewModal] = useState(false);
  const [applyLoading, setApplyLoading] = useState(false);

  const { state: previewState, requestPreview, reset: resetPreview } =
    useTournamentChangePreview(editingTournament?.id ?? null);

  const fetchTournaments = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const params: Record<string, string> = {};
      if (filterStatus !== "all") params.status = filterStatus;
      if (search) params.search = search;
      const data = await api.getTournaments(params);
      setTournaments(
        (data as any)?.tournaments ?? (data as any)?.data ?? (Array.isArray(data) ? data : [])
      );
    } catch {
      setTournaments([]);
    } finally {
      setLoading(false);
    }
  }, [filterStatus, search]);

  useEffect(() => {
    const timer = setTimeout(fetchTournaments, 300);
    return () => clearTimeout(timer);
  }, [fetchTournaments]);

  const handleCancel = async (id: string) => {
    if (!confirm("Cancel this tournament? This cannot be undone.")) return;
    setActionLoading(id);
    setError(null);
    try {
      const res = await fetch(`/api/tournaments/${id}/cancel`, {
        method: "POST",
        credentials: "include",
        headers: {
          "Content-Type": "application/json",
        },
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      setTournaments((prev) =>
        prev.map((t) => (t.id === id ? { ...t, status: "cancelled" as TournamentStatus } : t))
      );
    } catch (err) {
      setError(`Failed to cancel tournament: ${(err as Error).message}`);
    } finally {
      setActionLoading(null);
    }
  };

  // ── Edit handlers ─────────────────────────────────────────────────────────

  const openEditModal = (tournament: Tournament) => {
    setEditingTournament(tournament);
    setEditDraft({
      name: tournament.name,
      description: tournament.description ?? "",
      rules: "",
      maxParticipants: tournament.maxParticipants,
      entryFee: tournament.entryFee,
      prizePool: tournament.prizePool,
    });
    resetPreview();
  };

  const closeEditModal = () => {
    setEditingTournament(null);
    setEditDraft(null);
    setShowPreviewModal(false);
    resetPreview();
  };

  const handlePreviewChanges = () => {
    if (!editingTournament || !editDraft) return;
    requestPreview({
      name: editDraft.name !== editingTournament.name ? editDraft.name : undefined,
      description:
        editDraft.description !== (editingTournament.description ?? "")
          ? editDraft.description
          : undefined,
      rules: editDraft.rules || undefined,
      maxParticipants:
        editDraft.maxParticipants !== editingTournament.maxParticipants
          ? editDraft.maxParticipants
          : undefined,
      entryFee:
        editDraft.entryFee !== editingTournament.entryFee ? editDraft.entryFee : undefined,
      prizePool:
        editDraft.prizePool !== editingTournament.prizePool ? editDraft.prizePool : undefined,
    });
    setShowPreviewModal(true);
  };

  const handleApplyChanges = async () => {
    if (!editingTournament) return;
    setApplyLoading(true);
    setError(null);
    try {
      // Placeholder: replace with api.updateTournament(editingTournament.id, editDraft)
      await new Promise<void>((r) => setTimeout(r, 600));
      setTournaments((prev) =>
        prev.map((t) =>
          t.id === editingTournament.id
            ? {
                ...t,
                name: editDraft?.name ?? t.name,
                description: editDraft?.description || t.description,
                maxParticipants: editDraft?.maxParticipants ?? t.maxParticipants,
                entryFee: editDraft?.entryFee ?? t.entryFee,
                prizePool: editDraft?.prizePool ?? t.prizePool,
              }
            : t
        )
      );
      closeEditModal();
    } catch (err) {
      setError(`Failed to apply changes: ${(err as Error).message}`);
    } finally {
      setApplyLoading(false);
    }
  };

  const canEdit = (status: TournamentStatus) =>
    ["draft", "registration_open"].includes(status);

  const canCancel = (status: TournamentStatus) =>
    ["draft", "registration_open", "registration_closed"].includes(status);

  return (
    <ProtectedPage requiredRole="admin">
      <div className="container mx-auto p-6 space-y-8">
        <header className="flex flex-col md:flex-row md:items-center justify-between gap-4">
          <div>
            <h1 className="text-4xl font-extrabold tracking-tight lg:text-5xl text-gray-900 dark:text-gray-100">
              Tournament Management
            </h1>
            <p className="text-xl text-muted-foreground mt-1">
              List, create and cancel tournaments.
            </p>
          </div>
          <Button
            variant="primary"
            size="lg"
            className="bg-gradient-to-r from-purple-600 to-indigo-600 hover:from-purple-700 hover:to-indigo-700 border-none shadow-lg"
            onClick={() => setShowCreateModal(true)}
          >
            + Create Tournament
          </Button>
        </header>

        {/* Filters */}
        <div className="flex flex-wrap gap-3 items-center">
          <Input
            placeholder="Search tournaments…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className="w-64"
            aria-label="Search tournaments"
          />
          <div className="flex items-center gap-2">
            <label htmlFor="status-filter" className="text-sm font-medium text-muted-foreground">Status:</label>
            <select
              id="status-filter"
              className="bg-background border border-input h-10 px-3 py-2 rounded-md text-sm ring-offset-background focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              value={filterStatus}
              onChange={(e) => setFilterStatus(e.target.value as TournamentStatus | "all")}
            >
              <option value="all">All</option>
              <option value="draft">Draft</option>
              <option value="registration_open">Registration Open</option>
              <option value="registration_closed">Registration Closed</option>
              <option value="in_progress">In Progress</option>
              <option value="completed">Completed</option>
              <option value="cancelled">Cancelled</option>
            </select>
          </div>
        </div>

        {error && (
          <div className="p-4 bg-red-50 dark:bg-red-950/20 border border-red-200 dark:border-red-800 rounded-lg text-red-700 dark:text-red-300 text-sm">
            {error}
          </div>
        )}

        {/* Create modal placeholder */}
        {showCreateModal && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm">
            <Card className="w-full max-w-md shadow-2xl border-2">
              <CardHeader>
                <CardTitle>Create Tournament</CardTitle>
                <CardDescription>Fill in the details to create a new tournament.</CardDescription>
              </CardHeader>
              <CardContent>
                <p className="text-sm text-muted-foreground">
                  Tournament creation form — connect to <code className="bg-muted px-1 rounded">POST /api/tournaments</code> to implement.
                </p>
              </CardContent>
              <CardFooter className="flex justify-end gap-2">
                <Button variant="ghost" onClick={() => setShowCreateModal(false)}>Cancel</Button>
                <Button variant="primary" onClick={() => setShowCreateModal(false)}>Create</Button>
              </CardFooter>
            </Card>
          </div>
        )}

        {/* Edit modal — drives TournamentChangePreviewModal */}
        {editingTournament && editDraft && !showPreviewModal && (
          <div
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
            role="dialog"
            aria-modal="true"
            aria-label={`Edit ${editingTournament.name}`}
          >
            <Card className="w-full max-w-lg shadow-2xl border-2">
              <CardHeader>
                <CardTitle>Edit Tournament</CardTitle>
                <CardDescription>
                  Adjust fields below, then click "Preview changes" to see a
                  before/after diff before applying.
                </CardDescription>
              </CardHeader>
              <CardContent className="space-y-4">
                <div className="space-y-1.5">
                  <label htmlFor="edit-name" className="text-sm font-medium">
                    Name
                  </label>
                  <Input
                    id="edit-name"
                    value={editDraft.name}
                    onChange={(e) =>
                      setEditDraft((d) => d && { ...d, name: e.target.value })
                    }
                  />
                </div>
                <div className="space-y-1.5">
                  <label htmlFor="edit-description" className="text-sm font-medium">
                    Description
                  </label>
                  <textarea
                    id="edit-description"
                    value={editDraft.description}
                    onChange={(e) =>
                      setEditDraft((d) => d && { ...d, description: e.target.value })
                    }
                    rows={2}
                    className="w-full rounded-md border border-input bg-background px-3 py-2 text-sm ring-offset-background placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring resize-none"
                  />
                </div>
                <div className="space-y-1.5">
                  <label htmlFor="edit-rules" className="text-sm font-medium">
                    Rules
                  </label>
                  <textarea
                    id="edit-rules"
                    value={editDraft.rules}
                    onChange={(e) =>
                      setEditDraft((d) => d && { ...d, rules: e.target.value })
                    }
                    rows={3}
                    placeholder="Tournament rules text…"
                    className="w-full rounded-md border border-input bg-background px-3 py-2 text-sm ring-offset-background placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring resize-none"
                  />
                </div>
                <div className="grid grid-cols-3 gap-3">
                  <div className="space-y-1.5">
                    <label htmlFor="edit-max-participants" className="text-sm font-medium">
                      Max players
                    </label>
                    <Input
                      id="edit-max-participants"
                      type="number"
                      min={2}
                      max={1024}
                      value={editDraft.maxParticipants}
                      onChange={(e) =>
                        setEditDraft((d) =>
                          d && { ...d, maxParticipants: Number(e.target.value) }
                        )
                      }
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label htmlFor="edit-entry-fee" className="text-sm font-medium">
                      Entry fee
                    </label>
                    <Input
                      id="edit-entry-fee"
                      type="number"
                      min={0}
                      value={editDraft.entryFee}
                      onChange={(e) =>
                        setEditDraft((d) => d && { ...d, entryFee: Number(e.target.value) })
                      }
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label htmlFor="edit-prize-pool" className="text-sm font-medium">
                      Prize pool
                    </label>
                    <Input
                      id="edit-prize-pool"
                      type="number"
                      min={0}
                      value={editDraft.prizePool}
                      onChange={(e) =>
                        setEditDraft((d) => d && { ...d, prizePool: Number(e.target.value) })
                      }
                    />
                  </div>
                </div>
              </CardContent>
              <CardFooter className="flex justify-end gap-2">
                <Button variant="ghost" onClick={closeEditModal}>
                  Cancel
                </Button>
                <Button variant="primary" onClick={handlePreviewChanges}>
                  Preview changes →
                </Button>
              </CardFooter>
            </Card>
          </div>
        )}

        {/* Change preview modal */}
        {showPreviewModal && (
          <TournamentChangePreviewModal
            previewState={previewState}
            onConfirm={handleApplyChanges}
            onCancel={() => {
              setShowPreviewModal(false);
              resetPreview();
            }}
            applying={applyLoading}
          />
        )}

        {/* Tournament list */}
        {loading ? (
          <div className="p-8 text-center text-xl font-medium text-muted-foreground">
            Loading tournaments…
          </div>
        ) : tournaments.length === 0 ? (
          <Card className="bg-muted/50 border-dashed border-2">
            <CardContent className="flex flex-col items-center justify-center h-40 text-muted-foreground">
              <p>{search || filterStatus !== "all" ? "No tournaments match your filters." : "No tournaments found."}</p>
            </CardContent>
          </Card>
        ) : (
          <div className="grid md:grid-cols-2 xl:grid-cols-3 gap-4">
            {tournaments.map((tournament) => (
              <Card key={tournament.id} className="border-2 hover:shadow-lg transition-shadow duration-200">
                <CardHeader className="pb-3">
                  <div className="flex items-start justify-between gap-2">
                    <CardTitle className="text-lg leading-tight">{tournament.name}</CardTitle>
                    <span className={`px-2 py-0.5 rounded text-[10px] font-bold uppercase shrink-0 ${STATUS_COLORS[tournament.status]}`}>
                      {tournament.status.replace(/_/g, " ")}
                    </span>
                  </div>
                  <CardDescription className="text-xs font-mono text-muted-foreground">
                    #{tournament.id.substring(0, 8)}
                  </CardDescription>
                </CardHeader>
                <CardContent className="space-y-2 text-sm">
                  <div className="grid grid-cols-2 gap-2">
                    <div className="p-2 bg-muted/40 rounded">
                      <p className="text-xs text-muted-foreground uppercase tracking-wider">Game</p>
                      <p className="font-medium truncate">{tournament.gameType}</p>
                    </div>
                    <div className="p-2 bg-muted/40 rounded">
                      <p className="text-xs text-muted-foreground uppercase tracking-wider">Type</p>
                      <p className="font-medium truncate">{tournament.tournamentType?.replace(/_/g, " ")}</p>
                    </div>
                    <div className="p-2 bg-muted/40 rounded">
                      <p className="text-xs text-muted-foreground uppercase tracking-wider">Prize Pool</p>
                      <p className="font-medium">${tournament.prizePool?.toLocaleString() ?? "—"}</p>
                    </div>
                    <div className="p-2 bg-muted/40 rounded">
                      <p className="text-xs text-muted-foreground uppercase tracking-wider">Players</p>
                      <p className="font-medium">{tournament.currentParticipants ?? 0} / {tournament.maxParticipants}</p>
                    </div>
                  </div>
                  <p className="text-xs text-muted-foreground">
                    Starts: {tournament.startTime ? <EventTime date={tournament.startTime} mode="datetime" /> : "—"}
                  </p>
                </CardContent>
                <CardFooter className="pt-0 flex flex-col gap-2">
                  {canEdit(tournament.status) && (
                    <Button
                      variant="outline"
                      size="sm"
                      className="w-full"
                      onClick={() => openEditModal(tournament)}
                      disabled={actionLoading !== null}
                    >
                      Edit & preview changes
                    </Button>
                  )}
                  {canCancel(tournament.status) ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      className="w-full bg-red-600 hover:bg-red-700 text-white"
                      onClick={() => handleCancel(tournament.id)}
                      loading={actionLoading === tournament.id}
                      disabled={actionLoading !== null}
                    >
                      Cancel Tournament
                    </Button>
                  ) : (
                    <Button variant="outline" size="sm" className="w-full" disabled>
                      {tournament.status === "cancelled" ? "Cancelled" : "No Actions Available"}
                    </Button>
                  )}
                </CardFooter>
              </Card>
            ))}
          </div>
        )}
      </div>
    </ProtectedPage>
  );
}
