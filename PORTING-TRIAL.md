# Supervised trial: save paths, quit, reopen

Prove the existing GPUI Settings port preserves one desktop workflow before porting another feature. The deliverable is an automated comparison, not another settings implementation.

**Oracle.** Pin [Fast RimWorld Manager `8ee707a`](https://github.com/jlsnow301/fast-rimworld-manager/tree/8ee707ab556be316e019c3e8f1bfbc30c761f2d8). Its `src/features/settings/use-settings-controller.ts` invokes `save_path_settings` with `{ settings }`; `src-tauri/src/backend/paths/commands.rs` exposes save/load over real Tauri IPC. Both apps store `paths.json`. RimSort is the compatibility reference for mod workflows, not the oracle for this Tauri contract.

**Scope.** Read `src/shell/settings.rs` and `src/backend/paths/{commands,model,settings}.rs`. Preserve `load_path_settings(&Path) -> Result<PathSettings, String>` and `save_path_settings(&Path, &PathSettings) -> Result<(), String>`; no new application trait or IPC server. The GPUI equivalent is the native Settings action, not an emulated webview. Proposed new file: `tests/parity/path_settings.ps1`, a Windows desktop driver for the two real executables. Limit production fixes to the named settings files and only after demonstrating a mismatch. Exclude detection, mod scanning results, Steam, database downloads and cross-app profile migration.

**Before dispatch.** The planner pins both build revisions and demonstrates the driver can operate each real Settings form, observe completion, terminate and relaunch the process. Use separate disposable OS profiles with distinct fixture directories, no real game data or credentials. Verify the resolved config locations are isolated before writing. If a form cannot be driven or a profile cannot be isolated, stop; do not substitute a mocked invoke or direct Rust helper. The supervisor approves the baseline observations and file scope before implementation.

**One scenario, two adapters.** Run the same steps on each app; observe the legacy IPC path through its normal UI and the GPUI action through its own UI:

1. Start with no `paths.json`. Open Settings without clicking Detect. Record the four displayed fields and whether opening alone created a file.
2. Enter four distinct fixture paths, including a space and a non-ASCII character; save. Capture the save outcome separately from any subsequent scan status. Parse `paths.json` and assert `gamePath`, `configPath`, `localModsPath`, `workshopPath` equal their respective inputs.
3. Fully exit and relaunch against the same profile. Assert all four displayed values match. Change only the Workshop field, save, exit and reopen. Assert the new value survived, the other three did not change, and disk agrees with the UI.

**Fast feedback.** Use prebuilt executables and tiny, local fixtures. Wait for observable save, exit and window-ready events with bounded deadlines; do not use fixed sleeps. Run focused Rust tests during iteration, then run the paired scenario on each review candidate. Record elapsed time separately for builds, Rust tests and each app scenario. Aim for seconds on a warm run; measure the pilot before setting a hard test timeout. Never skip a restart or replace real IPC to hit a timing target.

**Pass.** Attach both app revisions, the exact driver command, exit status, and paired observations for each step. Normalize only the disposable profile prefix and JSON formatting. A missing run, swapped field or stale restart value fails. Existing settings unit tests cannot establish IPC or restart parity. Require `cargo fmt --all -- --check` and `pnpm run ci:suite` (locked check, Clippy and tests) on the candidate before blind review. Stop after review for the early audit; do not start a second slice automatically.
