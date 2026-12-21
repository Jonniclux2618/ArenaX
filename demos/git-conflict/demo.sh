#!/usr/bin/env bash
set -euo pipefail

demo_dir="$(mktemp -d "${TMPDIR:-/tmp}/arenax-git-conflict.XXXXXX")"

git -C "$demo_dir" init
git -C "$demo_dir" switch -c main
git -C "$demo_dir" config user.name "ArenaX Conflict Demo"
git -C "$demo_dir" config user.email "conflict-demo@example.invalid"

printf 'ArenaX release: 1.0\n' > "$demo_dir/message.txt"
git -C "$demo_dir" add message.txt
git -C "$demo_dir" commit -m "Add baseline release message"

git -C "$demo_dir" switch -c change-alpha
printf 'ArenaX release: 1.1-alpha\n' > "$demo_dir/message.txt"
git -C "$demo_dir" commit -am "Update release message on alpha"

git -C "$demo_dir" switch main
git -C "$demo_dir" switch -c change-beta
printf 'ArenaX release: 1.1-beta\n' > "$demo_dir/message.txt"
git -C "$demo_dir" commit -am "Update release message on beta"

git -C "$demo_dir" switch change-alpha
if git -C "$demo_dir" merge --no-edit change-beta; then
  printf 'Expected the demo branches to conflict, but the merge succeeded.\n' >&2
  exit 1
fi

if ! grep -q '^<<<<<<< ' "$demo_dir/message.txt"; then
  printf 'The merge failed without producing the expected conflict markers.\n' >&2
  exit 1
fi

printf '\nConflict status:\n'
git -C "$demo_dir" status --short
printf '\nConflict file:\n'
cat "$demo_dir/message.txt"
printf '\nTemporary repository: %s\n' "$demo_dir"
printf 'After editing the file, resolve and commit with:\n'
printf '  git -C %q add message.txt\n' "$demo_dir"
printf '  git -C %q commit -m %q\n' "$demo_dir" "Resolve release message conflict"
printf 'Remove it when finished with: rm -r -- %q\n' "$demo_dir"
