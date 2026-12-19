# Branching and releases

| Branch | Purpose |
|---|---|
| `main` | What to run. It is only ever moved forward by the release workflow. |
| `dev` | Where work lands, as one commit per batch of changes. |

## How a change reaches `main`

1. Work is committed to `dev` and pushed.
2. The **Release to main** workflow (`.github/workflows/release.yml`) runs on
   every push to `dev`: it runs the protocol and server tests, and if they pass
   it moves `main` forward to the same commit.
3. The same run builds `titan.exe` for Windows and `titan` for Linux and
   attaches them to the run (Actions tab, then the run, then "Artifacts").

The workflow can also be started by hand from the Actions tab ("Run
workflow"), for example to rebuild the downloads.

To update a server: `git pull origin main` and `cargo build --release`, or
download the build from the latest workflow run.

The version in `Cargo.toml` is what `/version` reports; what changed is
listed in [CHANGELOG.md](CHANGELOG.md), newest first. Version tags are only
made when a version is published (below).

## Publishing a version

A version is a tag such as `v0.80.0` with a release on GitHub that has the
ready-to-run programs attached. Either way of making one starts the
"Publish a version" workflow, which builds the server and the proxy for
Windows and Linux and attaches them:

- On GitHub: Releases, "Draft a new release", type a new tag, pick `main`
  as the target, write what changed, and publish.
- From your computer, on the commit to publish:

  ```bash
  git tag v0.80.0
  ```
  ```bash
  git push origin v0.80.0
  ```

  A release is then made for the tag, with notes listing the commits since
  the last one.

Each release gets two files: `titan-<tag>-windows.zip` and
`titan-<tag>-linux.tar.gz`. Inside are `titan`, `titan-proxy` and the install
notes. If the build fails, the release stays but has no files; fix the
problem and run the workflow again by hand from the Actions tab, giving it
the tag.
