# Branching and releases

| Branch | Purpose |
|---|---|
| `main` | What to run. It changes only through pull requests from `dev`. |
| `dev` | Where work lands, as one commit per batch of changes. |

## How a change reaches `main`

1. Work is committed to `dev` and pushed.
2. When `dev` is ready, a pull request from `dev` to `main` is opened and
   merged (`main` is protected: it cannot be pushed to directly).

To update a server: `git pull origin main` and `cargo build --release`, or
download the programs from the latest release.

The version in `Cargo.toml` is what `/version` reports; what changed is
listed in [CHANGELOG.md](CHANGELOG.md), newest first. Version tags are only
made when a version is published (below).

## Publishing a version

A version is a tag such as `v0.0.2-12.26` (the version, then the month and
year) with a release on GitHub that has the ready-to-run programs attached.
The "Publish a version" workflow (`.github/workflows/publish.yml`), the only
workflow, builds the server and the proxy for Windows and Linux and attaches
them. Any of these starts it:

- On GitHub: Releases, "Draft a new release", type a new tag, pick `main`
  as the target, and publish. Leave the description empty to have one
  written for you, or write your own.
- On GitHub: Actions, "Publish a version", "Run workflow", and type the new
  version. It is tagged on `main` (or the branch you give) first.
- From your computer, on the commit to publish:

  ```bash
  git tag v0.0.2-12.26
  ```
  ```bash
  git push origin v0.0.2-12.26
  ```

A release left without a description gets one: the changelog entries added
since the version before, and what the downloads hold. A description written
by hand is kept as it is.

Each release gets two files: `titan-<tag>-windows.zip` and
`titan-<tag>-linux.tar.gz`. Inside are `titan`, `titan-proxy`, the README,
the licence and the install notes. If the build fails, the release stays but
has no files; fix the problem and run the workflow again from the Actions
tab, giving it the same version.
