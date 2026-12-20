"use client";

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { api } from "@/lib/api";
import type { Club, ClubMembershipState } from "@/types/club";

export default function ClubPage({ params }: { params: { slug: string } }) {
  const [club, setClub] = useState<Club | null>(null);
  const [membership, setMembership] = useState<ClubMembershipState | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  const loadClub = useCallback(async (isActive: () => boolean = () => true) => {
    setLoading(true);
    setError("");
    try {
      const result = await api.getClub(params.slug);
      if (!isActive()) return;
      setClub(result);
      const state = await api.getClubMembership(result.id);
      if (isActive()) setMembership(state);
    } catch {
      if (isActive()) setError("This club could not be loaded. Please try again.");
    } finally {
      if (isActive()) setLoading(false);
    }
  }, [params.slug]);

  useEffect(() => {
    let active = true;
    void loadClub(() => active);
    return () => {
      active = false;
    };
  }, [loadClub]);

  const apply = async () => {
    if (!club) return;
    setError("");
    try {
      const application = await api.applyToClub(club.id);
      setMembership({ status: application.status });
    } catch {
      setError("Your application could not be submitted. Please try again.");
    }
  };

  const withdraw = async () => {
    if (!club) return;
    setError("");
    try {
      const application = await api.withdrawClubApplication(club.id);
      setMembership({ status: application.status });
    } catch {
      setError("Your application could not be withdrawn. Please try again.");
    }
  };

  const leave = async () => {
    if (!club) return;
    setError("");
    try {
      const membershipResult = await api.leaveClub(club.id);
      setMembership({ status: membershipResult.status });
    } catch {
      setError("You could not leave this club. Please try again.");
    }
  };

  return (
    <main className="mx-auto max-w-3xl space-y-6 px-4 py-10">
      <Link className="text-sm underline" href="/clubs">Back to clubs</Link>
      {loading && <p role="status">Loading club…</p>}
      {!loading && error && (
        <div role="alert">
          <p>{error}</p>
          <button className="mt-2 underline" onClick={() => void loadClub()} type="button">Retry</button>
        </div>
      )}
      {!loading && club && (
        <article className="space-y-5 rounded-lg border p-6">
          <header className="space-y-2">
            <h1 className="text-3xl font-bold">{club.name}</h1>
            <p className="text-muted-foreground">{club.description}</p>
          </header>
          <dl className="grid gap-3 sm:grid-cols-2">
            <div><dt className="font-medium">Game</dt><dd>{club.gameId}</dd></div>
            <div><dt className="font-medium">Owner</dt><dd>{club.owner.username}</dd></div>
            <div><dt className="font-medium">Members</dt><dd>{club.memberCount} / {club.maxMembers}</dd></div>
            <div>
              <dt className="font-medium">Rating range</dt>
              <dd>{club.minRating ?? "Any"}–{club.maxRating ?? "Any"}</dd>
            </div>
          </dl>
          <p>{club.isRecruiting ? "Accepting applications" : "Not currently recruiting"}</p>
          {membership?.status === "PENDING" ? (
            <div className="space-y-3">
              <p role="status">Application status: PENDING</p>
              <button className="rounded-md border px-4 py-2" onClick={() => void withdraw()} type="button">
                Withdraw application
              </button>
            </div>
          ) : membership?.status === "ACTIVE" && membership.role === "OWNER" ? (
            <p role="status">You own this club. Transfer ownership before leaving.</p>
          ) : membership?.status === "ACTIVE" ? (
            <div className="space-y-3">
              <p role="status">Membership status: ACTIVE ({membership.role})</p>
              <button className="rounded-md border px-4 py-2" onClick={() => void leave()} type="button">
                Leave club
              </button>
            </div>
          ) : (
            <button
              className="rounded-md bg-primary px-4 py-2 text-primary-foreground disabled:opacity-50"
              disabled={!club.isRecruiting || club.memberCount >= club.maxMembers}
              onClick={() => void apply()}
              type="button"
            >
              Apply to join
            </button>
          )}
        </article>
      )}
    </main>
  );
}
