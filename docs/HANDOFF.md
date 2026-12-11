# Handoff — moving the architect session from the MacBook to the CachyOS desktop

Written 2026-12-10 by the architect session (Opus). On the desktop, a new Claude Code session
continues the work from this file, `docs/BACKLOG.md`, the ADRs and the specs. Nothing else is needed.

## 1. State at handoff
| Task | PR | Branch | Status | Notes |
|---|---|---|---|---|
| T01 `eui-core` + CI | [#1](https://github.com/coreydeli/Exile-UI-Rusty/pull/1) | feature/T01-core-foundation | In review, CI green | Merge first: it brings the CI workflow and the PR template |
| T02 `eui-i18n` + `eui-gamedata` | [#2](https://github.com/coreydeli/Exile-UI-Rusty/pull/2) | feature/T02-i18n-gamedata | In review | No CI run (the workflow arrives with #1). Conflicts with #1 only in root `Cargo.toml`/`Cargo.lock`: keep both sides alphabetically, then regenerate the lock |
| T03 platform X11/Xwayland | [#3](https://github.com/coreydeli/Exile-UI-Rusty/pull/3) | feature/T03-platform-x11 | In review (25 unit + 11 Xvfb tests) | Stacked on #1 |
| T04 overlay host | (check `gh pr list`) | feature/T04-overlay-host | Agent was still running at handoff. If no PR exists, check the remote branch and re-dispatch T04 | Stacked on #1 |

Recommended merge order: #1 → #2 → T03 → T04 (rebase each stacked branch onto `Beta` after #1 merges, if GitHub reports conflicts).

### Decisions made after the specs were written (already reflected in specs/CLAUDE.md)
- `HotkeySpec` has `on_release` (AHK `… UP::` hotkeys).
- `PlatformEvent::GeometryChanged(GameGeometry)`: T03 fills it (`game_px_per_x11_px` from config). T08 refines the scale by pairing RandR with Wayland outputs.
- `eui-core` type-erases UI (`Arc<dyn Any>`). `eui-overlay` defines `DrawFn = Arc<dyn Fn(&egui::Context, &GameSpace) + Send + Sync>` and implements core's `UiSink`.
- `eui_gamedata::GameVersion` is separate from core's. T08 adds `From` impls.
- `gh` must target the fork: `gh repo set-default coreydeli/Exile-UI-Rusty` (or pass `--repo`).
- `.claude/` and `.DS_Store` are git-ignored. Never commit agent worktrees.
- `scripts/dev.sh` runs containers with `--init` (without it `xvfb-run` is PID 1 and hangs). Needs `catatonit` on the host (pulled in by Podman on Arch).
- T03: pass-through releases come from XI2 raw events (the grab ends after replay). The backend emits Press+Release for every id. The **hotkey engine (T08)** filters `on_release`, re-emits unmatched blocking keys and suppresses repeats. Reuse T03's X thread via `X11Platform::with_connection` / `connection_runner()` (T05 XTEST).
- **First thing to test on the desktop (PR #3 steps):** `eui-probe hotkeys --key "*capslock"` with PoE focused. KWin owns XKB state and may toggle CapsLock before Xwayland sees the grab. If CapsLock still toggles in game, raise T12 (evdev grab) in priority, or change the default omni-key away from CapsLock for the Xwayland mode.

## 2. Next dispatches (2 slots, Sonnet / high effort, worktree isolation)
1. **T05** injection + clipboard + desktop services: stack on T03's branch (merge `origin/Beta` in for docs).
2. **T07** capture (portal/PipeWire + KWin ScreenShot2): stack on T01's branch (or `Beta` once #1 is merged).
3. Then T06 (UI kit, needs T02 + T04) and T08 (app shell, needs T03–T06). See `docs/BACKLOG.md` "Planned dispatch waves".

The agent prompt template is the T03/T04 prompts' structure, preserved in §5.

## 3. One-time setup on the CachyOS desktop
```bash
sudo pacman -S --needed git github-cli podman nodejs npm catatonit base-devel rustup clang pkgconf \
  wayland libxkbcommon pipewire dbus tesseract tesseract-data-eng xorg-server-xvfb
rustup default stable                      # optional: native builds for running eui-probe/exile-ui
gh auth login                              # GitHub account coreydeli
npm install -g @colbymchenry/codegraph     # Codegraph CLI (Node ≥ 22.5)
grep "$USER" /etc/subuid /etc/subgid || sudo usermod --add-subuids 100000-165535 --add-subgids 100000-165535 "$USER"   # rootless Podman
mkdir -p ~/Code && cd ~/Code
git clone https://github.com/coreydeli/Exile-UI-Rusty.git && cd Exile-UI-Rusty
git checkout Beta
gh repo set-default coreydeli/Exile-UI-Rusty
git remote add upstream https://github.com/Lailloken/Exile-UI.git
codegraph init .
scripts/dev.sh check                       # builds the dev image with Podman, then fmt/clippy/test
```
- `scripts/dev.sh` works the same on Linux (Podman native, no VM). Agents must keep using it for
  `check`, so results match CI. Native `cargo build -p eui-probe` is fine for running probes on the desktop.
- Make sure you are in a **Plasma Wayland** session (`echo $XDG_SESSION_TYPE` → `wayland`).

## 4. Kickoff message to paste into the new Claude session (desktop app, folder `~/Code/Exile-UI-Rusty`)
> You are the architect (Opus) for Exile-UI-Rusty, continuing from the MacBook session. Read
> `docs/HANDOFF.md`, `docs/BACKLOG.md`, `CLAUDE.md`, `docs/README.md` (ADR index) and `docs/specs/00-conventions.md`.
> Rules: implementation goes to Sonnet agents at high effort, at most 2 at a time, each in a git worktree,
> one task = one feature branch = one PR into `Beta` (`gh pr create --repo coreydeli/Exile-UI-Rusty`).
> Dispatch the next ready task as soon as an agent finishes. Never wait for my PR review; stack
> branches on unmerged predecessors. Use Podman (never Docker) via `scripts/dev.sh`, and Codegraph for
> reading Rust code. Everything must work on KDE Plasma **Wayland**, and Linux-native tooling is preferred over new code.
> Refine a task's spec before dispatching it if needed. Keep `docs/BACKLOG.md` updated (architect-only).
> This machine is the CachyOS test box: after each platform PR, give me the `eui-probe` test steps.
> Start by checking the open PRs, then dispatch the next wave from HANDOFF §2.

## 5. Agent prompt template (as used for T03/T04)
- Role + task ID + one-line goal.
- Setup: `git fetch origin && git checkout -b <branch> <base> && git merge --no-edit origin/Beta`.
  Read CLAUDE.md, conventions, the task spec and the listed ADRs. Codegraph for Rust (`codegraph sync` first).
  AHK reference via grep/sed (read-only). Build/test only via `scripts/dev.sh` (Podman).
- Scope: exact crates/files allowed, what parallel agents are touching, how to avoid conflicts
  (new files in `tools/eui-probe/src/`, minimal edits to shared files), no `docs/BACKLOG.md` edits.
- Delivery: Conventional Commits ending `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`,
  `scripts/dev.sh check` green, push, `gh pr create --repo coreydeli/Exile-UI-Rusty --base Beta`,
  `Stacked on #N` when applicable, ticked acceptance criteria, owner test steps for CachyOS Plasma Wayland,
  body ends with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`. Never merge or force-push.
- Final report: PR URL, branch, SHA, criteria ✅/❌, tests, deviations, notes for dependent tasks.
