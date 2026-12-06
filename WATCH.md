`cargo check` fails in `gpui-pre-macros 0.3.15` on stable Rust 1.98.1 with E0658 because `derive_inspector_reflection.rs` calls unstable `str::trim_prefix` (`trim_prefix_suffix`, issue #142312). `cargo fmt --check` passes. This conflicts with GPUI Kit's installation guide, which says Rust 1.92 or later; verify the dependency release or documented toolchain requirement before treating this as an app-code error.
The first Windows `WM_SETTINGCHANGE` broadcast attempt failed because of PowerShell argument quoting; the corrected broadcast was sent. The Deno directory and user PATH entry were removed, and Node matched the official latest LTS.
The first PowerShell profile setup command failed because of shell quoting; the corrected command added the Vite+ `env.ps1` source line to the Windows PowerShell profile.
The first post-install verification command failed at Bash parsing due to nested quoting; rerunning it with a simpler command verified `vp v1.9.0`, system-first Node/pnpm resolution, and a passing `vp env doctor`.
The first workflow rename edit inserted its `MV` operation as a YAML line; it was removed and the workflow was then moved to `ci.yml`.
A stale `.prettierignore` removal attempt found the file already absent; Oxfmt uses the repository ignore rules and formats all supported files.
The Bash `rg` command was unavailable while scanning the cached macro crate; the repository search tool confirmed there is only one `trim_prefix` call.
The initial shell snapshot edit targeted the wrong anchors and left the import callback unparsable. The anchored correction restores the callback and places the export status in the export handler.
The first integrated Clippy run found pinned GPUI and quick-xml API mismatches. Use the `0.12.0` component source for GPUI API signatures; quick-xml `0.42` with `Reader::from_str` supplies string events, not byte events.
A later integration check found that GPUI `on_drag` requires a rendered entity of the same type as the drop payload, and `FocusHandle::focus` takes both the window and app context. Quick-xml CDATA events from the string reader also already contain text.
The recorded `.github/workflows/ci.yml` path was stale while scoping the port pilot. The active workflow is `.github/workflows/ci_suite.yml`; read `package.json` for its Rust gates.
The port-skill move check incorrectly required shared skills to resolve from `.agents/skills`; OMP selected `.claude/skills/gpui-kit`. Check the shared files in place and assert native discovery only for the moved skills.
The GPUI Kit `/docs/theming.md` URL returned 404. The theme guide is `/component/theme.md`; verify runtime setters against the pinned `gpui-component` source.
Before a mod list is loaded, Windows UI Automation exposes the left filter under “Installed mods”, not “Inactive mods”. Use UI Automation to activate buttons without moving the real pointer. Posted hover messages are not reliable for screenshots: GPUI re-samples the OS cursor when drawing. Its headless `painted_quads()` API uses `ScaledPixels` and can observe tooltip paint without taking over the desktop.
GPUI headless smoke queries require explicit observation for plain divs. Identify loading rows by pane and an unsigned index; unscoped IDs collide, and exact colors and device pixels are unreliable for animated skeletons. The edit tool rejects `PUT N*=:`; use `PUT N*:` for a block replacement.
Windows startup probes need an existing `AppData/Roaming` under a disposable `USERPROFILE`; otherwise `SHGetKnownFolderPath` fails before RimWorld path detection runs. Use a `.ps1` file to avoid JavaScript interpolating PowerShell variables. Wait for the app to exit and disable the NVIDIA shader cache to avoid a locked file during profile cleanup.
When a Windows startup probe inherits Steam registry detection, a disposable profile can still find the machine's game installation. To test an unavailable saved installation without changing Steam state, point the test settings to a nonexistent directory. Wait for dialog exit animation before checking that its controls are gone.

Include all four `PathSettings` fields in a hand-written `paths.json` fixture; missing fields stop startup path loading before the dialog opens.

Set GPUI `Hsla` opacity with `alpha(value)` for an absolute value; `opacity(factor)` multiplies the existing alpha. The pinned GPUI does not provide `with_alpha`.

Search pinned GPUI platform crates directly for appearance APIs; a recursive search across the entire Cargo registry timed out.

The native workspace probe initially tried to drag from a virtualized overscan row exposed by UI Automation outside the viewport. Scroll and drag from interior rows. Custom GPUI icons also need explicit registration in `ModIcons`; a working drag target can otherwise render without its grip.

The `rust-analyzer.exe` rustup proxy exists, but the active stable toolchain does not have the component installed. Install that component before using `lsp references` in this project.

The context-menu edit initially targeted a blank line hidden by the reader. Read exact insertion anchors before editing folded Rust sections.

For native menu probes, compare `MainWindowHandle` explicitly with `[IntPtr]::Zero`, wait for process exit before deleting the disposable profile, and avoid PowerShell aliases such as `Move`. The status bar is not exposed through UI Automation; capture the rendered status instead.

Use UI Automation Invoke for menu commands after opening the menu with a real right-click; pointer clicks landed on the wrong item during a probe. Save remains available for a clean list, so verify deletion against the rendered rows and the unchanged `ModsConfig.xml`, not the Save button.

The GPUI Kit `/component/scrollbar.md` URL returns 404; check the installed `gpui-component` scroll module for the API.

On Windows, a disposable `USERPROFILE` needs `APPDATA` at `AppData/Roaming` under that profile; using `Roaming` directly under the profile left the fixture mods unloaded.

Windows screen capture can include unrelated foreground windows even after `SetForegroundWindow`; invoke an app control before capturing and inspect the result.

The Collections input guide is not at `references/components/input.md` in the GPUI Kit skill; use the input link in the skill index or the pinned component source.

Batching two comparison replacements in one anchored edit left a literal `PUT` marker and duplicate function. The worker corrected both; use separate replacements if a block boundary is ambiguous.

The Windows Collections fixture hit the NVIDIA `DXCache` lock on cleanup. Wait for the disposable app process to exit before removing its profile.

The collection filter edit was rejected when it used folded output as anchors. Read the exact lines before applying the patch.

Windows UI Automation omits plain collection row titles and rows outside the virtualized viewport. Wait for the item count, assert visible checkbox labels, and inspect screenshots for installed-row opacity. Set all four paths to disposable directories to prevent Steam auto-detection from adding real mods.

Collection sync and toolbar reference lookups could not start Rust Analyzer: rustup reported that its stable toolchain did not have the `rust-analyzer` binary. Install the component before relying on symbol-aware lookups.

Collection sync needed an anchored-edit repair after replacing a handler line with its closing delimiter still outside the selected range. Read short declaration and event-handler ranges before editing them.

The next collection edit retained an extra closing brace after replacing an expression; use exact ranges through the closing delimiter. Collection checkboxes need a `SharedString` for a composite ID; the pinned GPUI does not accept `(&str, String)`.

Integrated collection Clippy found that `CircleMinus` is an asset icon, not a GPUI Component icon. Also avoid glob-importing GPUI's `test` attribute into ordinary Rust test modules.

Windows-only Cargo metadata needs `--filter-platform x86_64-pc-windows-msvc` in offline mode; otherwise resolution attempted to download an uncached Linux dependency. For bulk Rust replacements, use block anchors after fixing syntax, and keep edit commands separate from `+`-prefixed replacement lines.

Windows `dirs::config_dir()` resolves the roaming Known Folder rather than the process's `APPDATA` override. Verify the fixture profile is loaded before driving a native smoke test.

Native collection smoke: invoke PowerShell commands through `powershell.exe`; the outer shell interprets unquoted constructs as Bash. The detail shortcut uses `gpui_kit::component::Icon` to wrap the asset icon.
