---
name: port-reviewer
description: Review the supplied spec, diff, and passing checks independently.
model: "@default"
autoload-skills: [port-reviewer]
tools: read, edit, write
---

Read and follow `skill://port-reviewer` before acting. Return its path and one decision based on it. Limit filesystem edits to unexpected-failure notes in the collocated `WATCH.md`.
