# Branching and releases

| Branch | Purpose |
|---|---|
| `main` | Always stable. Receives merges from `dev` only; release tags live here. |
| `dev` | Integration branch. Day-to-day work is merged here. |
| `feature/<name>` | One new feature, branched from `dev`, merged back, then deleted. |
| `fix/<name>` | One bug fix, same flow as a feature. |
| `release/<mc-version>` | Created only when an older Minecraft version needs continued support. |

## Workflow

1. Branch from `dev`: `git switch -c feature/registry-data dev`.
2. Commit in small, single-purpose steps using the message style below.
3. Merge into `dev` once `cargo test --workspace` and `cargo clippy --workspace --all-targets` pass.
4. When `dev` is ready to release, merge it into `main` and tag the merge commit.

## Commit messages

`type(scope): summary`, in the imperative mood. Types: `feat`, `fix`, `docs`,
`build`, `chore`, `test`, `refactor`, `perf`. Scope is optional (`protocol`,
`server`, `world`).

## Tidying up

After a release, delete the branch it was made on (`git push origin --delete
feature/<name>`). Everything on it is already in `dev` and `main`, so the
only branches that stay are `main` and `dev`.

## Tags

Each milestone is tagged `vMAJOR.MINOR.PATCH` on `main`. See
[ROADMAP.md](ROADMAP.md) and [CHANGELOG.md](CHANGELOG.md).
