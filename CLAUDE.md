# Working conventions for this repo

- Commit directly to `main` — no feature branches, no PRs, unless the user explicitly asks for one.
- With every code change, including refactors and cleanups that don't change behaviour: bump the
  version in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json` (keep them equal;
  semver: patch for fixes and cleanups, minor for features, major for breaking changes) and add an
  entry under `## Changelog` in `README.md` describing it.
- A version change in `src-tauri/tauri.conf.json` pushed to `main` publishes a release, and every
  installed copy is then offered the update — so batch small changes into one version where sensible.
- Tag pushes are blocked from Claude Code sessions; the Release workflow creates the tag itself.
