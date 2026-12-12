# AGENTS.md

## Workflow

- **Always finish a task with a git commit.** As soon as the requested work is
  done and the checks below pass, stage the changes and create a commit with a
  descriptive message. Do not leave the working tree dirty unless the user
  explicitly asks to keep the changes uncommitted.
- Use the repository's commit style: a short Conventional Commits subject
  (`fix: …`, `feat: …`, `docs: …`, `chore: …`) and, when it helps, a body that
  explains what changed and why.
- Never commit generated artifacts: `dist/`, `target/`, `src-tauri/target/`,
  `src-tauri/gen/`, `ui/node_modules/`, `ui/dist/` are git-ignored, keep them
  that way.

## Checks before committing

- Rust: `cargo test --workspace` and `cargo build --workspace`.
- UI: `cd ui && npm run check` (and `npm run build` when the bundle matters).

If a check cannot be run (tool missing, no network), say so in the commit body
or in the final answer instead of silently skipping it.
