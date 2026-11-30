# Git merge-conflict demo

This self-contained demo creates a temporary Git repository, makes two branches
change the same line, and merges them to produce a real content conflict. It
does not modify the ArenaX working tree or your global Git configuration.

## Run the demo

From the ArenaX repository root, run:

```sh
bash demos/git-conflict/demo.sh
```

The script prints the temporary repository path and the conflict markers in
`message.txt`. It leaves the merge in progress so you can inspect and resolve
it yourself.

## Resolve the conflict

Open the printed `message.txt` path and replace the conflict-marked section
with the version you want to keep, for example:

```text
ArenaX release: 1.1
```

The script prints the exact `git add` and `git commit` commands for its
temporary repository. Run those commands after editing the file.

To abandon the merge instead, run this command, replacing the placeholder with
the path printed by the script:

```sh
git -C <temporary-repository-path> merge --abort
```

Remove the temporary repository when you are finished.
