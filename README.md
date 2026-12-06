# Faster RimWorld Manager

This is not ready AT ALL so please don't download this expecting it to work.

I made this repo entirely with agents and some of my own architectural opinions.
'but it's a slop repo!' - you bet, and I wouldn't even fault you for that
objection. Here's the issue: I play Rimworld with over 1200 mods and the
existing mod manager really struggles. I also have some free tokens from Github
Copilot. You can see why this exists now. Part of it, well, is that I just want
to see if it's possible.

## Local development

Install [Rust](https://rust-lang.org/learn/get-started/), then run:

```sh
cargo run --locked
```

The app starts with your system's light or dark theme. Use the sun/moon button to switch themes for the current session.

The app tries to detect RimWorld on startup. If it cannot find the installation or configuration folder, launch RimWorld once, then open Settings to auto-detect or enter the paths manually. Local mod and Steam Workshop paths are optional.

Back up `ModsConfig.xml` before using the app with an existing setup.

Select a mod to inspect it. Drag a row to reorder it or move it between the active and inactive lists. Right-click a row to activate or deactivate it, check for a Workshop update, or remove its files where supported. Unsubscribing opens the item in Steam; confirm the unsubscribe there. Sort using mod and community rules, then save the active load order to `ModsConfig.xml`. Imports accept RimWorld mod lists and saves, RimSort JSON, and text lists; exports contain the active package IDs as text.

If the game or another manager changes `ModsConfig.xml` while this app is open, export any unsaved order you want to keep, then refresh before saving again. Workshop checks report available updates and can send selected update requests to the Steam client; Steam handles the downloads.

Open **Collections → Followed collections** to add public RimWorld Workshop collection links or IDs. Added collections are followed by default and checked at startup. Removing a collection stops tracking it without changing your mods. You can also pause following from the collection’s **More** menu. Add linked collections explicitly if you want to follow them too.

Open **Diff**, select the additions or removals you want, then choose **Apply selected**. **More → Select all additions** selects the additions without selecting removals. Active mods unrelated to the changes are listed for reference. Steam handles subscriptions and downloads. After a download finishes, use **More → Rescan installed mods** to stage the mod in your draft. If another followed collection still needs a removed item, the app keeps it. **Save** writes your draft to `ModsConfig.xml`.

Open an individual collection to see installed matches and missing items. Use **Ignored** or **Membership updates** to jump to those sections, or **Recheck** to refresh only that collection. Use **Ignore** to stop prompting about an item in that collection, or **Restore** to include it again. **Missing only** filters the item rows; you can hide or dim non-matches.

For automatic subscriptions, build the optional Steam helper with `cargo build --release --locked --features steam-client --bin faster-rimworld-manager --bin rimworld-workshop-steam`. Place `rimworld-workshop-steam` (or `rimworld-workshop-steam.exe`) and the matching Valve Steamworks redistributable from `target/release/build/steamworks-sys-*/out` beside the manager. Steam must be running under an account with access to RimWorld. The manager opens without the helper; you can still open Workshop links and manage subscriptions in Steam manually.

## Credits

- [RimSort](https://github.com/RimSort/RimSort) is the reference for gaps in RimWorld compatibility and mod-list handling.
