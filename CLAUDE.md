# Working conventions for this repo

- Commit directly to `main` — no feature branches, no PRs, unless the user explicitly asks for one.
- Windows and Mac have **separate versions and update feeds** (see "Releases" in README.md):
  - Windows version: `src-tauri/tauri.conf.json` (keep `src-tauri/Cargo.toml` and `package.json`
    equal to it). Changing it on `main` publishes a Windows release (`vX.Y.Z`, the repo's "latest"
    release) and every installed Windows copy is offered the update.
  - Mac version: `src-tauri/tauri.macos.conf.json`. Changing it on `main` publishes a Mac release
    (`mac-vX.Y.Z`, pre-release) and every installed Mac copy is offered the update.
- With every code change, bump the version of the platform(s) it affects (semver: patch for fixes
  and cleanups, minor for features, major for breaking changes) and add a changelog entry under
  `## Changelog` in `README.md`, prefixed **Windows** or **Mac**. Exception: a refactor with no
  behaviour change on a platform may wait for that platform's next real release — record it under
  "Windows — not yet released" / "Mac — not yet released" in the changelog instead of bumping.
- Don't bump a platform's version for changes that only affect the other platform: its users would
  be offered an update that changes nothing for them.
- Tag pushes are blocked from Claude Code sessions; the release workflows create tags themselves.
