"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { api } from "@/lib/api";
import type { Club } from "@/types/club";

export default function ClubsPage() {
  const [clubs, setClubs] = useState<Club[]>([]);
  const [search, setSearch] = useState("");
  const [gameId, setGameId] = useState("");
  const [rating, setRating] = useState("");
  const [recruitingOnly, setRecruitingOnly] = useState(true);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [applicationStatus, setApplicationStatus] = useState<Record<string, string>>({});
  const [applicationErrors, setApplicationErrors] = useState<Record<string, string>>({});

  const loadClubs = () => {
    setLoading(true);
    setError("");
    const parsedRating = rating === "" ? undefined : Number(rating);
    void api
      .getClubs({
        search: search.trim() || undefined,
        gameId: gameId.trim() || undefined,
        rating: parsedRating,
        recruitingOnly,
      })
      .then(setClubs)
      .catch(() => setError("Clubs could not be loaded. Please try again."))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError("");
    const parsedRating = rating === "" ? undefined : Number(rating);
    void api
      .getClubs({
        search: search.trim() || undefined,
        gameId: gameId.trim() || undefined,
        rating: parsedRating,
        recruitingOnly,
      })
      .then((result) => {
        if (active) setClubs(result);
      })
      .catch(() => {
        if (active) setError("Clubs could not be loaded. Please try again.");
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [search, gameId, rating, recruitingOnly]);

  const apply = async (club: Club) => {
    setApplicationErrors((current) => ({ ...current, [club.id]: "" }));
    try {
      const application = await api.applyToClub(club.id);
      setApplicationStatus((current) => ({ ...current, [club.id]: application.status }));
    } catch {
      setApplicationErrors((current) => ({
        ...current,
        [club.id]: "Your application could not be submitted. Please try again.",
      }));
    }
  };

  return (
    <main className="mx-auto max-w-6xl space-y-8 px-4 py-10">
      <header className="space-y-2">
        <h1 className="text-3xl font-bold">Find a club</h1>
        <p className="text-muted-foreground">
          Browse active public clubs and apply to one that fits your game.
        </p>
      </header>

      <div className="grid gap-4 rounded-lg border p-4 sm:grid-cols-2 lg:grid-cols-4">
        <label className="space-y-1 text-sm">
          <span>Search clubs</span>
          <input
            aria-label="Search clubs"
            className="w-full rounded-md border bg-background px-3 py-2"
            onChange={(event) => setSearch(event.target.value)}
            value={search}
          />
        </label>
        <label className="space-y-1 text-sm">
          <span>Game ID</span>
          <input
            aria-label="Game ID"
            className="w-full rounded-md border bg-background px-3 py-2"
            onChange={(event) => setGameId(event.target.value)}
            value={gameId}
          />
        </label>
        <label className="space-y-1 text-sm">
          <span>Rating</span>
          <input
            aria-label="Rating"
            className="w-full rounded-md border bg-background px-3 py-2"
            max={10000}
            min={0}
            onChange={(event) => setRating(event.target.value)}
            type="number"
            value={rating}
          />
        </label>
        <label className="flex items-center gap-2 self-end pb-2 text-sm">
          <input
            checked={recruitingOnly}
            onChange={(event) => setRecruitingOnly(event.target.checked)}
            type="checkbox"
          />
          Accepting applications
        </label>
      </div>

      <section aria-busy={loading} aria-label="Club results" aria-live="polite">
        {loading && <p role="status">Loading clubs…</p>}
        {!loading && error && (
          <div className="space-y-3" role="alert">
            <p>{error}</p>
            <button className="underline" onClick={loadClubs} type="button">Retry</button>
          </div>
        )}
        {!loading && !error && clubs.length === 0 && (
          <p className="rounded-lg border border-dashed p-8 text-center text-muted-foreground">
            No clubs match these filters yet. Try changing your search.
          </p>
        )}
        {!loading && !error && clubs.length > 0 && (
          <ul className="grid gap-4 md:grid-cols-2">
            {clubs.map((club) => (
              <li className="space-y-4 rounded-lg border p-5" key={club.id}>
                <div className="space-y-2">
                  <h2 className="text-xl font-semibold">
                    <Link className="hover:underline" href={`/clubs/${encodeURIComponent(club.slug)}`}>
                      {club.name}
                    </Link>
                  </h2>
                  <p className="text-sm text-muted-foreground">{club.description}</p>
                  <p className="text-sm">
                    {club.gameId} · {club.memberCount}/{club.maxMembers} members · Owner: {club.owner.username}
                  </p>
                  {(club.minRating !== null || club.maxRating !== null) && (
                    <p className="text-sm text-muted-foreground">
                      Rating range: {club.minRating ?? "Any"}–{club.maxRating ?? "Any"}
                    </p>
                  )}
                </div>
                {applicationStatus[club.id] ? (
                  <p role="status">Application status: {applicationStatus[club.id]}</p>
                ) : (
                  <button
                    className="rounded-md bg-primary px-4 py-2 text-primary-foreground disabled:opacity-50"
                    disabled={!club.isRecruiting || club.memberCount >= club.maxMembers}
                    onClick={() => void apply(club)}
                    type="button"
                  >
                    Apply to join
                  </button>
                )}
                {applicationErrors[club.id] && <p role="alert">{applicationErrors[club.id]}</p>}
              </li>
            ))}
          </ul>
        )}
      </section>
    </main>
  );
}
