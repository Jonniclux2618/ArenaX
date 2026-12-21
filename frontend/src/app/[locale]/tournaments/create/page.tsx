"use client";

import { useEffect, useMemo, useState } from "react";
import { useRouter } from "next/navigation";
import Link from "next/link";
import { ArrowLeft, Trophy, Save, Trash2, AlertTriangle } from "lucide-react";
import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  CardDescription,
} from "@/components/ui/Card";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { useAuth } from "@/hooks/useAuth";
import { ProtectedPage } from "@/components/navigation/ProtectedPage";
import { clearFormDraft, loadFormDraft, saveFormDraft } from "@/lib/drafts/formDraft";

type TournamentDraft = {
  name: string;
  description: string;
  maxParticipants: number;
  entryFee: number;
  prizePool: number;
};

const DRAFT_FORM_KEY = "tournament.create";
const DRAFT_TTL_MS = 24 * 60 * 60 * 1000;

export default function CreateTournamentPage() {
  const router = useRouter();
  const { user } = useAuth();
  const userScope = user?.id ?? "anon";

  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [maxParticipants, setMaxParticipants] = useState(16);
  const [entryFee, setEntryFee] = useState(0);
  const [prizePool, setPrizePool] = useState(0);
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [draftNotice, setDraftNotice] = useState<string | null>(null);

  const draftData: TournamentDraft = useMemo(() => ({
    name, description, maxParticipants, entryFee, prizePool,
  }), [name, description, maxParticipants, entryFee, prizePool]);

  useEffect(() => {
    const loaded = loadFormDraft<TournamentDraft>({ formKey: DRAFT_FORM_KEY, userScope, resourceId: "new" });
    if (loaded.status === "ok" && loaded.draft) {
      setDraftNotice(`Unsaved draft found (saved ${new Date(loaded.draft.savedAt).toLocaleString()}). Restore or discard it.`);
    } else if (loaded.status === "expired") {
      setDraftNotice("A previous draft expired and was discarded.");
    } else if (loaded.status === "invalid") {
      setDraftNotice("A previous draft could not be read and was discarded.");
    }
  }, [userScope]);

  useEffect(() => {
    const hasContent = !!(name.trim() || description.trim() || entryFee || prizePool || maxParticipants !== 16);
    if (!hasContent) return;
    const handle = window.setTimeout(() => {
      saveFormDraft({
        formKey: DRAFT_FORM_KEY,
        userScope,
        resourceId: "new",
        baseVersion: "create:v1",
        data: draftData,
        ttlMs: DRAFT_TTL_MS,
      });
    }, 600);
    return () => window.clearTimeout(handle);
  }, [draftData, userScope, name, description, entryFee, prizePool, maxParticipants]);

  const restoreDraft = () => {
    const loaded = loadFormDraft<TournamentDraft>({ formKey: DRAFT_FORM_KEY, userScope, resourceId: "new" });
    if (loaded.status === "ok" && loaded.draft) {
      const d = loaded.draft.data;
      setName(d.name ?? "");
      setDescription(d.description ?? "");
      setMaxParticipants(Number(d.maxParticipants ?? 16));
      setEntryFee(Number(d.entryFee ?? 0));
      setPrizePool(Number(d.prizePool ?? 0));
      setDraftNotice("Draft restored. Review before submitting.");
    } else {
      setDraftNotice("No draft available to restore.");
    }
  };

  const discardDraft = () => {
    clearFormDraft({ formKey: DRAFT_FORM_KEY, userScope, resourceId: "new" });
    setDraftNotice("Draft discarded.");
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) {
      setError("Tournament name is required.");
      return;
    }
    setIsSubmitting(true);
    setError(null);
    try {
      // Placeholder — replace with api.createTournament(...)
      await new Promise((r) => setTimeout(r, 500));
      clearFormDraft({ formKey: DRAFT_FORM_KEY, userScope, resourceId: "new" });
      router.push("/tournaments");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create tournament.");
    } finally {
      setIsSubmitting(false);
    }
  };

  return (
    <ProtectedPage>
      <div className="min-h-screen bg-background px-4 py-8">
        <div className="max-w-2xl mx-auto space-y-6">
          {/* Back link */}
          <Link
            href="/tournaments"
            className="inline-flex items-center gap-2 text-sm text-muted-foreground hover:text-foreground transition-colors"
          >
            <ArrowLeft className="h-4 w-4" />
            Back to tournaments
          </Link>

          <Card>
            <CardHeader>
              <CardTitle className="flex items-center gap-2 text-2xl">
                <Trophy className="h-6 w-6 text-yellow-500" />
                Create Tournament
              </CardTitle>
              <CardDescription>
                Set up your tournament details below. You can edit these after
                creation until registration opens.
              </CardDescription>
            </CardHeader>

            <CardContent>
              {draftNotice && (
                <div className="mb-4 rounded-lg border border-amber-300/60 bg-amber-50 p-3 text-sm text-amber-900 dark:border-amber-700/50 dark:bg-amber-950/30 dark:text-amber-100" role="status" aria-live="polite">
                  <div className="flex items-start gap-2">
                    <AlertTriangle className="mt-0.5 h-4 w-4 flex-shrink-0" />
                    <div className="flex-1">
                      <p>{draftNotice}</p>
                      <p className="mt-1 text-xs opacity-80">Drafts are stored locally on this device for 24 hours, scoped to your account, and never auto-submitted.</p>
                      <div className="mt-2 flex gap-2">
                        <Button type="button" size="sm" variant="outline" onClick={restoreDraft}>
                          <Save className="mr-1 h-3.5 w-3.5" /> Restore draft
                        </Button>
                        <Button type="button" size="sm" variant="ghost" onClick={discardDraft}>
                          <Trash2 className="mr-1 h-3.5 w-3.5" /> Discard
                        </Button>
                      </div>
                    </div>
                  </div>
                </div>
              )}
              <form onSubmit={handleSubmit} className="space-y-5">
                {/* Name */}
                <div className="space-y-1.5">
                  <label
                    htmlFor="tournament-name"
                    className="text-sm font-medium"
                  >
                    Tournament name <span className="text-destructive">*</span>
                  </label>
                  <Input
                    id="tournament-name"
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder="e.g. Weekly Ranked Cup"
                    required
                  />
                </div>

                {/* Description */}
                <div className="space-y-1.5">
                  <label
                    htmlFor="tournament-description"
                    className="text-sm font-medium"
                  >
                    Description
                  </label>
                  <textarea
                    id="tournament-description"
                    value={description}
                    onChange={(e) => setDescription(e.target.value)}
                    rows={3}
                    placeholder="Brief description of rules and format…"
                    className="w-full rounded-md border border-input bg-background px-3 py-2 text-sm ring-offset-background placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring resize-none"
                  />
                </div>

                {/* Number grid */}
                <div className="grid grid-cols-1 sm:grid-cols-3 gap-4">
                  <div className="space-y-1.5">
                    <label
                      htmlFor="max-participants"
                      className="text-sm font-medium"
                    >
                      Max participants
                    </label>
                    <Input
                      id="max-participants"
                      type="number"
                      min={2}
                      max={256}
                      value={maxParticipants}
                      onChange={(e) =>
                        setMaxParticipants(Number(e.target.value))
                      }
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label
                      htmlFor="entry-fee"
                      className="text-sm font-medium"
                    >
                      Entry fee ($)
                    </label>
                    <Input
                      id="entry-fee"
                      type="number"
                      min={0}
                      step={0.01}
                      value={entryFee}
                      onChange={(e) => setEntryFee(Number(e.target.value))}
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label
                      htmlFor="prize-pool"
                      className="text-sm font-medium"
                    >
                      Prize pool ($)
                    </label>
                    <Input
                      id="prize-pool"
                      type="number"
                      min={0}
                      step={0.01}
                      value={prizePool}
                      onChange={(e) => setPrizePool(Number(e.target.value))}
                    />
                  </div>
                </div>

                {/* Error */}
                {error && (
                  <p className="text-sm text-destructive" role="alert">
                    {error}
                  </p>
                )}

                {/* Actions */}
                <div className="flex gap-3 pt-2">
                  <Button
                    type="submit"
                    loading={isSubmitting}
                    disabled={isSubmitting}
                    className="flex-1"
                  >
                    Create tournament
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => router.back()}
                  >
                    Cancel
                  </Button>
                </div>
              </form>
            </CardContent>
          </Card>
        </div>
      </div>
    </ProtectedPage>
  );
}
