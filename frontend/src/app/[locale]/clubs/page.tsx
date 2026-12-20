"use client";

import { FormEvent, useEffect, useState } from "react";
import { ProtectedPage } from "@/components/navigation/ProtectedPage";
import { useAuth } from "@/hooks/useAuth";
import { api } from "@/lib/api";
import {
  ClubOnboarding,
  ClubPendingMembership,
  ClubParticipationReport,
  ClubRecoveryRequest,
  ClubSummary,
} from "@/types/club";

const isManager = (role: string) => role === "OWNER" || role === "ADMIN";

export default function ClubsPage() {
  const { user } = useAuth();
  const [clubs, setClubs] = useState<ClubSummary[]>([]);
  const [selectedId, setSelectedId] = useState("");
  const [onboarding, setOnboarding] = useState<ClubOnboarding | null>(null);
  const [report, setReport] = useState<ClubParticipationReport | null>(null);
  const [recoveryRequests, setRecoveryRequests] = useState<ClubRecoveryRequest[]>([]);
  const [pendingMembers, setPendingMembers] = useState<ClubPendingMembership[]>([]);
  const [newName, setNewName] = useState("");
  const [reason, setReason] = useState("");
  const [invitationUrl, setInvitationUrl] = useState("");
  const [invitationId, setInvitationId] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const refreshClubs = async () => {
    const result = await api.getMyClubs();
    setClubs(result);
    if (!selectedId && result[0]) setSelectedId(result[0].id);
  };

  useEffect(() => {
    if (!user) return;
    let active = true;
    api.getMyClubs().then((result) => {
      if (!active) return;
      setClubs(result);
      setSelectedId((current) => current || result[0]?.id || "");
    }).catch((err) => {
      if (active) setError(err instanceof Error ? err.message : "Could not load clubs.");
    });
    return () => { active = false; };
  }, [user]);

  useEffect(() => {
    if (!selectedId) {
      setOnboarding(null);
      setReport(null);
      setRecoveryRequests([]);
      setPendingMembers([]);
      return;
    }
    if (clubs.find((club) => club.id === selectedId)?.status === "PENDING") {
      setOnboarding(null);
      setReport(null);
      setRecoveryRequests([]);
      setPendingMembers([]);
      return;
    }
    let active = true;
    setError("");
    Promise.all([
      api.getClubOnboarding(selectedId),
      api.getClubRecoveryRequests(selectedId),
    ]).then(([setup, requests]) => {
      if (!active) return;
      setOnboarding(setup);
      setRecoveryRequests(requests);
      if (isManager(setup.role)) {
        Promise.all([
          api.getClubParticipationReport(selectedId),
          api.getPendingClubMemberships(selectedId),
        ]).then(([value, pending]) => {
          if (active) {
            setReport(value);
            setPendingMembers(pending);
          }
        }).catch((err) => {
          if (active) setError(err instanceof Error ? err.message : "Could not load the report.");
        });
      } else {
        setReport(null);
        setPendingMembers([]);
      }
    }).catch((err) => {
      if (active) setError(err instanceof Error ? err.message : "Could not load this club.");
    });
    return () => { active = false; };
  }, [selectedId, clubs]);

  const handleCreateClub = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      const club = await api.createClub(newName);
      setNewName("");
      setSelectedId(club.id);
      await refreshClubs();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not create club.");
    } finally {
      setBusy(false);
    }
  };

  const saveOnboarding = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!onboarding) return;
    const form = new FormData(event.currentTarget);
    setBusy(true);
    setError("");
    try {
      const updated = await api.updateClubOnboarding(onboarding.club.id, {
        name: String(form.get("name") ?? ""),
        description: String(form.get("description") ?? ""),
        rules: String(form.get("rules") ?? ""),
        safetySettings: {
          visibility: form.get("visibility") === "PUBLIC" ? "PUBLIC" : "INVITE_ONLY",
          requireApproval: form.get("requireApproval") === "on",
        },
        completedSteps: {
          profile: form.get("profileComplete") === "on",
          rules: form.get("rulesComplete") === "on",
          safety: form.get("safetyComplete") === "on",
        },
      });
      setOnboarding(updated);
      await refreshClubs();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not save onboarding.");
    } finally {
      setBusy(false);
    }
  };

  const publishClub = async () => {
    if (!onboarding) return;
    setBusy(true);
    setError("");
    try {
      await api.publishClub(onboarding.club.id);
      setOnboarding(await api.getClubOnboarding(onboarding.club.id));
      await refreshClubs();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not publish club.");
    } finally {
      setBusy(false);
    }
  };

  const createInvite = async () => {
    if (!onboarding) return;
    setBusy(true);
    setError("");
    try {
      const invitation = await api.createInvitationLink({
        targetType: "CLUB",
        targetId: onboarding.club.id,
        expiresInHours: 168,
        maxUses: 10,
      });
      setInvitationId(invitation.id);
      const path = window.location.pathname.replace(/\/clubs\/?$/, "/clubs/invite");
      setInvitationUrl(`${window.location.origin}${path}#token=${encodeURIComponent(invitation.token)}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not create an invitation.");
    } finally {
      setBusy(false);
    }
  };

  const revokeInvite = async () => {
    if (!invitationId) return;
    setBusy(true);
    setError("");
    try {
      await api.revokeInvitationLink(invitationId);
      setInvitationId("");
      setInvitationUrl("");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not revoke the invitation.");
    } finally {
      setBusy(false);
    }
  };

  const startRecovery = async (event: FormEvent) => {
    event.preventDefault();
    if (!selectedId) return;
    setBusy(true);
    setError("");
    try {
      await api.requestClubRecovery(selectedId, reason);
      setReason("");
      setRecoveryRequests(await api.getClubRecoveryRequests(selectedId));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not request ownership recovery.");
    } finally {
      setBusy(false);
    }
  };

  const reviewRecovery = async (request: ClubRecoveryRequest, decision: "APPROVE" | "REJECT") => {
    if (!selectedId) return;
    setBusy(true);
    setError("");
    try {
      await api.reviewClubRecovery(selectedId, request.id, decision);
      setRecoveryRequests(await api.getClubRecoveryRequests(selectedId));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not review the recovery request.");
    } finally {
      setBusy(false);
    }
  };

  const completeRecovery = async (request: ClubRecoveryRequest) => {
    if (!selectedId) return;
    setBusy(true);
    setError("");
    try {
      await api.completeClubRecovery(selectedId, request.id);
      setRecoveryRequests(await api.getClubRecoveryRequests(selectedId));
      await refreshClubs();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not complete the ownership transfer.");
    } finally {
      setBusy(false);
    }
  };

  const reviewMembership = async (member: ClubPendingMembership, approve: boolean) => {
    if (!selectedId) return;
    setBusy(true);
    setError("");
    try {
      await api.reviewClubMembership(selectedId, member.userId, approve);
      setPendingMembers(await api.getPendingClubMemberships(selectedId));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not review the membership.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <ProtectedPage>
      <main className="mx-auto max-w-4xl space-y-6 px-4 py-8">
        <header>
          <h1 className="text-3xl font-bold">Clubs</h1>
          <p className="mt-2 text-muted-foreground">
            Set up your club, invite members, and review private aggregate participation reports.
          </p>
        </header>

        {error && <p role="alert" className="rounded border border-destructive p-3 text-destructive">{error}</p>}

        <form onSubmit={handleCreateClub} className="flex flex-wrap gap-3">
          <label className="sr-only" htmlFor="club-name">New club name</label>
          <input
            id="club-name"
            className="min-w-60 flex-1 rounded border bg-background px-3 py-2"
            value={newName}
            onChange={(event) => setNewName(event.target.value)}
            maxLength={60}
            minLength={2}
            placeholder="New club name"
            required
          />
          <button disabled={busy} className="rounded bg-primary px-4 py-2 text-primary-foreground">
            Create club
          </button>
        </form>

        {clubs.length > 0 && (
          <label className="block space-y-2">
            <span className="text-sm font-medium">Your clubs</span>
            <select
              className="w-full rounded border bg-background px-3 py-2"
              value={selectedId}
              onChange={(event) => setSelectedId(event.target.value)}
            >
              {clubs.map((club) => (
                <option key={club.id} value={club.id}>
                  {club.name} ({club.status === "PENDING" ? "approval pending" : club.role.toLowerCase()})
                </option>
              ))}
            </select>
          </label>
        )}

        {!clubs.length && <p className="text-muted-foreground">You are not a member of any clubs yet.</p>}

        {clubs.find((club) => club.id === selectedId)?.status === "PENDING" && (
          <p role="status" className="rounded border p-3">
            Your invitation was accepted. A club admin must approve your membership before you can access club details.
          </p>
        )}

        {onboarding && (
          <section className="space-y-5 rounded-lg border p-5">
            <div>
              <h2 className="text-xl font-semibold">{onboarding.club.name}</h2>
              <p className="text-sm text-muted-foreground">
                Your role: {onboarding.role.toLowerCase()}.
                {!isManager(onboarding.role) && " Only owners and admins can edit setup or view reports."}
              </p>
            </div>

            {isManager(onboarding.role) && !onboarding.club.publishedAt ? (
              <form key={onboarding.club.id} onSubmit={saveOnboarding} className="space-y-4">
                <label className="block space-y-1">
                  <span className="text-sm font-medium">Club name</span>
                  <input name="name" defaultValue={onboarding.club.name} maxLength={60} required className="w-full rounded border bg-background px-3 py-2" />
                </label>
                <label className="block space-y-1">
                  <span className="text-sm font-medium">Profile description (optional)</span>
                  <textarea name="description" defaultValue={onboarding.club.description ?? ""} maxLength={500} rows={2} className="w-full rounded border bg-background px-3 py-2" />
                </label>
                <label className="block space-y-1">
                  <span className="text-sm font-medium">Club rules (optional)</span>
                  <textarea name="rules" defaultValue={onboarding.club.rules ?? ""} maxLength={5000} rows={3} className="w-full rounded border bg-background px-3 py-2" />
                </label>
                <label className="block space-y-1">
                  <span className="text-sm font-medium">Discoverability</span>
                  <select name="visibility" defaultValue={onboarding.club.safetySettings.visibility} className="w-full rounded border bg-background px-3 py-2">
                    <option value="INVITE_ONLY">Invite only</option>
                    <option value="PUBLIC">Public</option>
                  </select>
                </label>
                <label className="flex items-center gap-2 text-sm">
                  <input name="requireApproval" type="checkbox" defaultChecked={onboarding.club.safetySettings.requireApproval} />
                  Require approval for membership requests
                </label>
                <fieldset className="space-y-2">
                  <legend className="text-sm font-medium">Setup checklist</legend>
                  {onboarding.checklist.steps.map((step) => (
                    <label key={step.key} className="flex items-start gap-2 text-sm">
                      <input
                        name={`${step.key}Complete`}
                        type="checkbox"
                        defaultChecked={step.complete}
                      />
                      <span>
                        {step.label}{step.requiredToPublish ? " (required to publish)" : " (optional)"} — {step.recommendation}
                      </span>
                    </label>
                  ))}
                </fieldset>
                <div className="flex flex-wrap gap-3">
                  <button disabled={busy} className="rounded border px-4 py-2">Save progress</button>
                  <button
                    type="button"
                    disabled={busy || !onboarding.checklist.canPublish}
                    onClick={publishClub}
                    className="rounded bg-primary px-4 py-2 text-primary-foreground disabled:opacity-50"
                  >
                    Publish club
                  </button>
                </div>
              </form>
            ) : (
              <ul className="space-y-2">
                {onboarding.checklist.steps.map((step) => (
                  <li key={step.key} className="text-sm">
                    {step.complete ? "Complete" : "Recommended"}: {step.label}
                    {step.requiredToPublish ? " (required to publish)" : " (optional)"}
                  </li>
                ))}
                {onboarding.club.publishedAt && <li className="text-sm font-medium">Published</li>}
              </ul>
            )}

            {isManager(onboarding.role) && (
              <section className="space-y-2 border-t pt-4">
                <h3 className="font-semibold">Membership requests</h3>
                {!pendingMembers.length && <p className="text-sm text-muted-foreground">No pending memberships.</p>}
                {pendingMembers.map((member) => (
                  <article key={member.id} className="flex items-center justify-between gap-3 rounded border p-3 text-sm">
                    <span>{member.user.username} · requested {new Date(member.createdAt).toLocaleDateString()}</span>
                    <span className="flex gap-2">
                      <button disabled={busy} onClick={() => reviewMembership(member, true)} className="rounded border px-3 py-1">Approve</button>
                      <button disabled={busy} onClick={() => reviewMembership(member, false)} className="rounded border px-3 py-1">Reject</button>
                    </span>
                  </article>
                ))}
              </section>
            )}

            {isManager(onboarding.role) && (
              <section className="space-y-2 border-t pt-4">
                <h3 className="font-semibold">Share an invitation</h3>
                <p className="text-sm text-muted-foreground">Links expire after 7 days and allow up to 10 new members.</p>
                <button disabled={busy || Boolean(invitationId)} onClick={createInvite} className="rounded border px-4 py-2">
                  Create invite link
                </button>
                {invitationUrl && (
                  <label className="block space-y-1">
                    <span className="text-sm">Copy and share this link. It is shown only once.</span>
                    <input readOnly value={invitationUrl} onFocus={(event) => event.currentTarget.select()} className="w-full rounded border bg-background px-3 py-2" />
                  </label>
                )}
                {invitationId && (
                  <button type="button" disabled={busy} onClick={revokeInvite} className="rounded border px-4 py-2">
                    Revoke this invitation
                  </button>
                )}
              </section>
            )}

            {isManager(onboarding.role) && report && (
              <section className="space-y-2 border-t pt-4">
                <h3 className="font-semibold">Participation report (last {report.periodDays} days)</h3>
                {report.suppressed ? (
                  <p className="text-sm text-muted-foreground">
                    Report suppressed until at least {report.minimumCohortSize} distinct members have finalized match participation.
                  </p>
                ) : (
                  <p className="text-sm">
                    {report.finalizedMatches} finalized matches · {report.participatingMembers} participating members ·{" "}
                    {report.outcomes?.wins} wins / {report.outcomes?.losses} losses / {report.outcomes?.draws} draws
                  </p>
                )}
              </section>
            )}

            <section className="space-y-3 border-t pt-4">
              <h3 className="font-semibold">Ownership recovery</h3>
              <p className="text-sm text-muted-foreground">
                Recovery reasons and reviews are visible to active club members and retained for operational history. Do not include sensitive personal information.
              </p>
              {onboarding.role !== "OWNER" && (
                <form onSubmit={startRecovery} className="space-y-2">
                  <label className="block space-y-1">
                    <span className="text-sm">Request succession if the owner has been inactive for 90 days</span>
                    <textarea value={reason} onChange={(event) => setReason(event.target.value)} minLength={10} maxLength={500} required rows={2} className="w-full rounded border bg-background px-3 py-2" />
                  </label>
                  <button disabled={busy} className="rounded border px-4 py-2">Request ownership recovery</button>
                </form>
              )}
              {recoveryRequests.map((request) => {
                const canReview =
                  request.status === "PENDING" &&
                  request.requestedById !== user?.id &&
                  onboarding.role !== "OWNER";
                const readyToComplete = request.status === "PENDING" && Date.now() >= new Date(request.coolingUntil).getTime();
                return (
                  <article key={request.id} className="rounded border p-3 text-sm">
                    <p>
                      Request by {request.requestedBy.username}: {request.status.toLowerCase()}
                      {request.contested ? " (contested; two reviews required)" : ""}
                    </p>
                    <p className="text-muted-foreground">Cooling period ends {new Date(request.coolingUntil).toLocaleString()}.</p>
                    {canReview && (
                      <div className="mt-2 flex gap-2">
                        <button disabled={busy} onClick={() => reviewRecovery(request, "APPROVE")} className="rounded border px-3 py-1">Approve</button>
                        <button disabled={busy} onClick={() => reviewRecovery(request, "REJECT")} className="rounded border px-3 py-1">Reject</button>
                      </div>
                    )}
                    {readyToComplete && (
                      <button disabled={busy} onClick={() => completeRecovery(request)} className="mt-2 rounded border px-3 py-1">
                        Complete transfer if review requirements are met
                      </button>
                    )}
                  </article>
                );
              })}
            </section>
          </section>
        )}
      </main>
    </ProtectedPage>
  );
}
