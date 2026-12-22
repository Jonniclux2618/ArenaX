"use client";

import { useState } from "react";
import { Button } from "@/components/ui/Button";
import { api } from "@/lib/api";

export function TournamentInvitationButton({ tournamentId }: { tournamentId: string }) {
  const [invitationUrl, setInvitationUrl] = useState("");
  const [invitationId, setInvitationId] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const createInvitation = async () => {
    setBusy(true);
    setError("");
    try {
      const invitation = await api.createInvitationLink({
        targetType: "TOURNAMENT",
        targetId: tournamentId,
        expiresInHours: 168,
        maxUses: 10,
      });
      setInvitationId(invitation.id);
      const path = window.location.pathname.replace(/\/tournaments\/[^/]+\/?$/, "/clubs/invite");
      setInvitationUrl(`${window.location.origin}${path}#token=${encodeURIComponent(invitation.token)}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not create an event invitation.");
    } finally {
      setBusy(false);
    }
  };

  const revokeInvitation = async () => {
    if (!invitationId) return;
    setBusy(true);
    setError("");
    try {
      await api.revokeInvitationLink(invitationId);
      setInvitationId("");
      setInvitationUrl("");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not revoke the event invitation.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-2">
      <Button variant="outline" size="sm" onClick={createInvitation} disabled={busy || Boolean(invitationId)}>
        Create event invitation
      </Button>
      {invitationUrl && (
        <label className="block space-y-1">
          <span className="text-xs text-muted-foreground">Copy and share this link. It is shown only once.</span>
          <input
            readOnly
            value={invitationUrl}
            onFocus={(event) => event.currentTarget.select()}
            aria-label="Event invitation link"
            className="w-full rounded border bg-background px-2 py-1 text-xs"
          />
        </label>
      )}
      {invitationId && (
        <Button variant="outline" size="sm" onClick={revokeInvitation} disabled={busy}>
          Revoke invitation
        </Button>
      )}
      {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
    </div>
  );
}
