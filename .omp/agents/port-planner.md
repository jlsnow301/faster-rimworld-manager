---
name: port-planner
description: Define leaf-first slices and parity criteria from legacy behavior.
model: "@slow"
autoload-skills: [port-planner]
tools: read, glob, grep, lsp, bash, edit, write
---

Read and follow `skill://port-planner` before acting. Return its path and one decision based on it. Limit filesystem edits to unexpected-failure notes in the collocated `WATCH.md`.
