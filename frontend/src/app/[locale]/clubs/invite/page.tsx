"use client";

import { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { Button } from "@/components/ui/Button";
import { useAuth } from "@/hooks/useAuth";
import { api } from "@/lib/api";
import { InvitationPreview } from "@/types/club";

const PENDING_INVITATION_TOKEN_KEY = "pending-club-invitation-token";

export default function ClubInvitationPage() {
  const router = useRouter();
  const { user } = useAuth();
  const [token, setToken] = useState("");
  const [preview, setPreview] = useState<InvitationPreview | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const url = new URL(window.location.href);
    const fragment = new URLSearchParams(url.hash.replace(/^#/, ""));
    const pendingToken = window.sessionStorage.getItem(PENDING_INVITATION_TOKEN_KEY);
    const fragmentToken = fragment.get("token");
    const invitationToken = fragmentToken ?? pendingToken ?? "";
    const hadQueryToken = url.searchParams.has("token");
    if (hadQueryToken) url.searchParams.delete("token");
    if (fragmentToken || hadQueryToken) {
      window.history.replaceState(window.history.state, "", `${url.pathname}${url.search}`);
    }
    if (pendingToken) window.sessionStorage.removeItem(PENDING_INVITATION_TOKEN_KEY);
    setToken(invitationToken);
  }, []);

  useEffect(() => {
    if (!token) {
      setError("This invitation link is invalid.");
      return;
    }
    let active = true;
    api.previewInvitation(token).then((value) => {
      if (active) setPreview(value);
    }).catch((err) => {
      if (active) setError(err instanceof Error ? err.message : "This invitation is no longer available.");
    });
    return () => { active = false; };
  }, [token]);

  const continueToInvitation = async () => {
    if (!user) {
      const returnUrl = new URL(window.location.href);
      returnUrl.searchParams.delete("token");
      const returnTo = `${returnUrl.pathname}${returnUrl.search}`;
      window.sessionStorage.setItem(PENDING_INVITATION_TOKEN_KEY, token);
      router.push(`/login?returnTo=${encodeURIComponent(returnTo)}`);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const result = await api.acceptInvitation(token);
      router.replace(result.target.kind === "club" ? "/clubs" : result.redirectPath ?? `/tournaments/${result.target.id}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not accept this invitation.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="mx-auto max-w-xl space-y-5 px-4 py-12">
      <h1 className="text-2xl font-bold">Invitation</h1>
      {preview ? (
        <>
          <p>
            You have been invited to {preview.target.kind === "club" ? "join" : "view"}{" "}
            <strong>{preview.target.name}</strong>.
          </p>
          <p className="text-sm text-muted-foreground">
            This link expires {new Date(preview.expiresAt).toLocaleString()} and has {preview.remainingUses} uses remaining.
          </p>
          <Button onClick={continueToInvitation} disabled={busy}>
            {user ? "Accept invitation" : "Sign in to continue"}
          </Button>
        </>
      ) : !error ? (
        <p>Loading invitation details…</p>
      ) : null}
      {error && <p role="alert" className="text-destructive">{error}</p>}
    </main>
  );
}
