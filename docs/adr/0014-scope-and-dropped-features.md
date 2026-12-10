# ADR-0014: Scope — dropped, deferred and changed features

- Status: Accepted
- Date: 2026-12-10

| Item (AHK) | Decision | Reason |
|---|---|---|
| GeForce NOW support (`Init_geforce`, `vars.client.stream`) | **Dropped** | Not a Linux target. The stream code paths are removed. |
| AHK add-ons (`add-ons\loader`, `Init_addons`) | **Dropped** | An AHK plugin ABI makes no sense in Rust. Possibly revisited as a Rust plugin API later. |
| Self-updater (download zip, `UpdateDownload`) | **Changed** | Replaced by an "update available" notice from GitHub Releases of this fork. Installation goes through packaging. |
| Quick PoB (`QuickPoB`, PoB window manipulation) | **Deferred** | Path of Building runs under Wine/pobfrontend. Window re-styling of another app is not possible on Wayland. Revisit later. |
| Cheat-sheet type "app" (`app.lnk`) | **Changed** | Launch a user-configured command line or `.desktop` file through `gtk-launch`/`xdg-open`. |
| Multi-threading toggle (`settings.general.MultiThreading`) | **Dropped** | Always multi-threaded (ADR-0010). |
| Exclusive fullscreen | **Unsupported** | Same as upstream. |
| Emergency restart hotkey (`^!space` → `LLK_Restart`) | **Kept** | Implemented as re-exec of the binary (`std::os::unix::process::CommandExt::exec`). |
| `Reload` (46 uses: language switch, settings changes) | **Kept semantically** | Prefer in-process re-init of the affected feature. Full re-exec only where AHK needs it (language change). |
| Donations/news panels | **Kept** (low priority) | News comes from upstream `data/announcements.json`. Owner may retarget it. |
| Everything else in README "Main Features" | **Port** | See BACKLOG. |
