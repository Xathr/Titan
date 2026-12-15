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

There are no version tags. The version in `Cargo.toml` is what `/version`
reports; what changed is listed in [CHANGELOG.md](CHANGELOG.md), newest first.
