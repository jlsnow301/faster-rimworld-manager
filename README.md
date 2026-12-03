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

Open Settings to auto-detect or enter the RimWorld installation, configuration, local mod, and Steam Workshop paths.

Back up `ModsConfig.xml` before using the app with an existing setup.

Select a mod to inspect it. Drag mods between the active and inactive lists or use the row buttons. Arrange the load order manually or sort using mod and community rules, then save to `ModsConfig.xml`. Imports accept RimWorld mod lists and saves, RimSort JSON, and text lists; exports contain the active package IDs as text.

If the game or another manager changes `ModsConfig.xml` while this app is open, export any unsaved order you want to keep, then refresh before saving again. Workshop checks report available updates and can send selected update requests to the Steam client; Steam handles the downloads.

## Credits

- [RimSort](https://github.com/RimSort/RimSort) is the reference for gaps in RimWorld compatibility and mod-list handling.
