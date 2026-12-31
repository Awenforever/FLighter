# FLighter release procedure (maintainers)

> Applies to the 1.0.0 release and later. This document is a procedure, not a release: the
> tag and GitHub Release are created only after every Pending item in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md)
> is resolved or explicitly waived in writing by the owner, and CI is green on `main`.

## 0. Preconditions

- `docs/RELEASE_ACCEPTANCE.md`: no Pending item left unwaived; final 8-hour soak result recorded.
- CI green on `main` (format, clippy, tests, release build).
- Build host: Rust 1.100.1 (`rust-toolchain.toml`), MSVC Build Tools 2022, Windows 10/11 SDK `rc.exe`
  (for the embedded icon), Inno Setup 6.7.3 `ISCC.exe` (per-user install is fine). Cargo can run
  offline when the registry cache is populated (`CARGO_NET_OFFLINE=true`).
- A clean checkout is used for the final artifacts; `dist/` is git-ignored and never committed.

## 1. Bump the version to 1.0.0

1. `Cargo.toml` → `[workspace.package] version = "1.0.0"` (all crates inherit it).
2. `packaging/flighter.iss` → `#define AppVersion "1.0.0"` (fallback for manual ISCC runs; `scripts/package.ps1` also passes `/DAppVersion` read from `Cargo.toml`).
3. `README.md` → status block (`v0.1.0-dev` → `v1.0.0`), English summary and packaging notes (remove “not published yet” once released).
4. The UI About footer reads `env!("CARGO_PKG_VERSION")` automatically — no edit needed.
5. Rebuild and sanity-check: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --offline`, `cargo build --workspace --release`, then `target\release\flighterctl.exe --help` shows `flighterctl 1.0.0`.

## 2. Update the release notes

- [RELEASE_NOTES.md](RELEASE_NOTES.md): change the title/status from DRAFT to the release date; refresh **Verification at time of writing** and **Still being verified before release** with the final soak numbers, final hardware results and any waived limitations; keep **Known limitations** and **How to roll back to the vendor application** accurate.
- Update the release checklist in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) (all boxes except the tag/Release line).

## 3. Build and verify the artifacts from a clean checkout

```powershell
git clone --depth 1 --branch main https://github.com/Awenforever/FLighter.git <clean-dir>
cd <clean-dir>
$env:CARGO_NET_OFFLINE = "true"   # only when the cargo cache is populated
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\package.ps1 -Build -IsccPath "<path>\ISCC.exe"
```

- Outputs in `dist/`: `FLighter-1.0.0-win64-portable.zip`, `FLighter-1.0.0-win64-setup.exe`, `SHA256SUMS.txt`.
- Verify: `SHA256SUMS.txt` matches `Get-FileHash`; all three exes extract the FLighter icon; zip contains daemon/ui/ctl + LICENSE/NOTICE/README; silent install/uninstall round-trip (`setup.exe /VERYSILENT /CURRENTUSER /SUPPRESSMSGBOXES /NORESTART /DIR=<test dir>`) leaves `%LOCALAPPDATA%\FLighter\config.json` intact; installed `flighterctl doctor` runs.
- Inno Setup embeds a timestamp: hashes change on every recompile. Record the hashes of the final build in the release notes.

## 4. Commit, CI, merge

- Commit the bump + docs on a release branch (e.g. `release/1.0.0`) with the usual trailers (`Agent-ID`, `Modified-At`), open a PR, wait for CI, squash-merge to `main`, wait for the `main` CI run to succeed.

## 5. Tag and publish the GitHub Release

```powershell
git checkout main; git pull --ff-only origin main
git tag -a v1.0.0 -m "FLighter 1.0.0"
git push origin v1.0.0
gh release create v1.0.0 `
  dist\FLighter-1.0.0-win64-setup.exe `
  dist\FLighter-1.0.0-win64-portable.zip `
  dist\SHA256SUMS.txt `
  --title "FLighter 1.0.0" --notes-file <final-release-notes.md>
```

- Confirm the three assets are attached, checksums match, and the release page shows the rollback instructions.

## 6. Post-release handover

- Update the CollabCenter `projects/apps/flighter/PROJECT.md` (HEAD = release commit, tag, artifact hashes) and append a `LOG.md` entry with final evidence and residual risks.
- Record any waived limitation explicitly; keep it in the release notes.
- Announce the rollback path: exit FLighter → optional `flighterctl autostart off` and uninstall/delete the portable folder (config kept under `%LOCALAPPDATA%\FLighter`) → start DX Light; never run both lighting writers at once.

## 6a. Post-release update check

- Start a mock daemon + the released `flighter-ui.exe` (or use the installed copy) and open Settings → Diagnostics → 软件更新: with v1.0.0 as the latest GitHub release the status must read `已是最新版本（v1.0.0）` (English: `You're up to date (v1.0.0)`). This proves the live GitHub API path and asset selection against the published release; a version-to-version upgrade is first exercised by the next release (the download + SHA-256 + tamper path is covered by the loopback test and unit tests).

## 7. If a release is wrong

1. Delete (or replace) the GitHub Release and tag `v1.0.0` (owner decision).
2. Revert the bump commit on `main` via a PR and re-run CI.
3. Fix, re-run sections 1–5 with a new tag.
4. Users can always fall back to DX Light using the rollback steps above; FLighter never modifies the vendor installation or its Run entry.

