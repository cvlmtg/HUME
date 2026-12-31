# Releasing

Maintainer checklist. Contributors don't need this — see `CONTRIBUTING.md`.

1. `scripts/release.sh [<version> [<next-version>]]` (e.g. `0.11.0` or `v0.11.0`) on `main` or a maintenance branch (`X.Y.x`), clean tree. Prompts for either version left out (defaulting to the version staged in `Cargo.toml`, and to the next minor on `main` / next patch on a maintenance branch). Runs fmt + `test-all.sh`, promotes the changelog's `## Unreleased` section, bumps `hume-editor`'s version, syncs `Cargo.lock`, commits, tags — then bumps `Cargo.toml` again to the next dev version in a second commit, so `--version` reflects the version in progress rather than the one just tagged.
2. `git push origin <branch> --follow-tags` — carries both commits and the tag, and triggers `release.yml` (the platform archives, the GitHub Release, then the Homebrew formula and the winget pull request) and, on `main`, the nightly build.

## Package managers

`release.yml`'s `homebrew` job writes `Formula/hume.rb` with `scripts/homebrew-formula.sh` and pushes it to [`cvlmtg/homebrew-tap`](https://github.com/cvlmtg/homebrew-tap). It reads the `HOMEBREW_TAP_TOKEN` repo secret: a fine-grained token for that one repo, with Contents read and write. When it fails after the release is published, re-run only that job; nothing else depends on it.

To check a formula before a release, generate it from downloaded archives, `brew tap-new` a local tap, copy it into the tap's `Formula/`, then `brew trust --tap`, `brew style` and `brew audit --strict` it there.

`release.yml`'s `winget` job runs [Komac](https://github.com/russellbanks/Komac), which copies the newest `cvlmtg.HUME` manifest in [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs), points it at the release's Windows archive, and opens a pull request from the `winget-pkgs` fork of the token's account. The release reaches winget when that repository's checks and moderators merge the pull request. The job reads the `WINGET_TOKEN` repo secret: a classic token with the `public_repo` scope, because Komac cannot open the pull request with a fine-grained one. That token can write to every public repository its account can push to. When the job fails after the release is published, re-run only that job; nothing else depends on it.

The job pins Komac with `KOMAC_VERSION` and `KOMAC_SHA256`; the hash of a newer version is in that Komac release's `SHA256SUMS`. To check what a release would submit, run the job's `komac update` line with `--dry-run` in place of `--submit`: it prints the manifests and submits nothing. Komac copies a manifest's tags and descriptions from one version to the next. To change them along with a version that is not submitted yet, run the `komac update` line by hand with `--output <directory> --dry-run` in place of `--submit`, edit the manifests it writes, and open the pull request with `komac submit <directory>`. Once the version is submitted, the change is a commit on its open pull request or, after the merge, a pull request of its own.

## Patching an older release

```sh
git switch -c 0.10.x v0.10.0   # only when a patch is actually needed
```

Fix location depends on whether `main` still has the bug:

- **Both lines have it** — fix on `main` first, `git cherry-pick -x <sha>` onto `0.10.x`. Never the reverse: that's how a patch ships in `0.10.1` and is silently missing from `0.11.0`.
- **Only the old line has it** — commit directly on `0.10.x`. Confirm on `main` first: a bug that survived a refactor in a different shape is the case above, not this one.
- **Embargoed security fix** — maintenance branch first, `main` the same day.

Then steps 1–2 above, on `0.10.x`.

### Changelog after a backport

Every release's section lives on `main`, patches included. Write it on the maintenance branch (`release.yml` reads the changelog as of the tag it was triggered by), then copy it onto `main` after tagging as an ordinary doc commit — no cherry-pick, `main`'s changelog has diverged.

Order by **version**, not chronology: `## [0.10.1]` sits below `## [0.11.0]` even though it shipped later, so patches stay grouped with their line. `release.yml` matches its own heading and stops at the next `## [`, so this doesn't affect tooling.

Three or more live lines at once → split per line (`CHANGELOG/0.10.md`, Node/Kubernetes-style) instead of hand-sorting one file.
