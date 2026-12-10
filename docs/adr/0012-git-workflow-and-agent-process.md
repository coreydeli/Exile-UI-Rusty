# ADR-0012: Git workflow and multi-agent delivery process

- Status: Accepted
- Date: 2026-12-10

## Roles
- **Owner** (Corey): evaluates every PR first, may send it to Opus agents for
  cross-review, merges into `Beta`, and does runtime testing on CachyOS.
- **Architect** (Opus): owns ADRs, specs and `docs/BACKLOG.md`. Dispatches tasks,
  refines specs before each dispatch, and resolves spec questions.
- **Implementers** (Sonnet, high effort): at most **2 concurrently**. One task = one
  branch = one PR.

## Branches
| Branch | Purpose | Base / PR target |
|---|---|---|
| `main` | Upstream-tracking + releases | — |
| `Beta` | Integration branch for the Rust port | from `main` |
| `feature/T<NN>-<slug>` | New functionality from the backlog | from `Beta` (or stacked, see below) → PR into `Beta` |
| `bug/<issue-or-slug>` | Defect found in `Beta` | from `Beta` → `Beta` |
| `hotfix/<slug>` | Urgent fix on a release | from `main` → `main` (+ back-merge to `Beta`) |
| `chore/<slug>`, `docs/<slug>`, `ci/<slug>` | Tooling, docs, CI | from `Beta` → `Beta` |

### Stacked branches (no waiting for review)
The owner reviews asynchronously and the architect does **not** wait for merges. If
task B depends on task A and A's PR is not merged yet:
- B branches from `feature/T<A>-…`. Its PR **targets `Beta`**, and the PR body says
  `Stacked on #<A's PR> — review/merge that first`.
- After A merges, B is rebased onto `Beta` (by the architect or a follow-up agent run) if GitHub doesn't retarget cleanly.
- Independent tasks always branch from the latest `origin/Beta`.

## Commits and PRs
- Conventional Commits: `feat(eui-core): …`, `fix(overlay): …`, `docs(adr): …`, `ci: …`, `chore: …`.
- Every commit ends with the attribution trailer provided by the environment.
- PR title: `T<NN>: <task title>`. Body template (`.github/pull_request_template.md`):
  Summary · Spec link · AHK reference functions ported · Deviations from spec (with
  reasons) · Test evidence (`scripts/dev.sh check` output tail) · Manual test steps for
  the owner on CachyOS · Open questions.
- A PR must pass `scripts/dev.sh check` locally (fmt, clippy `-D warnings`, tests)
  and the CI workflow.
- Implementers **never merge** and never push to `Beta`/`main` directly.

## Agent working rules (also in `CLAUDE.md`)
- Work in an isolated git worktree. Never touch another task's files.
- Read `CLAUDE.md`, the relevant ADRs and the task spec first.
- **Code reading**: use **Codegraph** (`codegraph explore|node|query|callers|callees`)
  for the Rust workspace. Run `codegraph sync` after pulling. Codegraph does not index
  AutoHotkey, so read the AHK reference files with normal file reads, limited to the
  functions named in the spec.
- If the spec is ambiguous, pick the most faithful-to-AHK option, record it under
  "Deviations / decisions" in the PR, and continue. Stop only when blocked.
