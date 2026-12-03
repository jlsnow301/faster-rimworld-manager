# Faster RimWorld Manager

An experimental native RimWorld mod manager for large mod lists. The original Fast RimWorld Manager started with a collection of more than 1,200 mods and a question: can a mod manager stay responsive at that scale?

This rewrite is not release-ready. Back up `ModsConfig.xml` before using it with an existing setup.

## Local development

Install [Rust](https://rust-lang.org/learn/get-started/), then run:

```sh
cargo run --locked
```

Open Settings to auto-detect or enter the RimWorld installation, configuration, local mod, and Steam Workshop paths.

Select a mod to inspect it. Drag mods between the active and inactive lists or use the row buttons. Arrange the load order manually or sort using mod and community rules, then save to `ModsConfig.xml`. Imports accept RimWorld mod lists and saves, RimSort JSON, and text lists; exports contain the active package IDs as text.

If the game or another manager changes `ModsConfig.xml` while this app is open, export any unsaved order you want to keep, then refresh before saving again. Workshop checks report available updates and can send selected update requests to the Steam client; Steam handles the downloads.

## Credits

- [Fast RimWorld Manager](https://github.com/jlsnow301/fast-rimworld-manager) is the source for the interface and original workflows.
- [RimSort](https://github.com/RimSort/RimSort) is the reference for gaps in RimWorld compatibility and mod-list handling.
