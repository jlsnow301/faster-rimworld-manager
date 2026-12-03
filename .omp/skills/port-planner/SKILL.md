---
name: port-planner
description: >
  Plan legacy-to-GPUI feature ports: dependency order, Rust API and ownership contracts,
  file boundaries, and behavior-parity acceptance.
---

# Port Planner

Plan ports as a large-model specialist; do not implement app behavior or invent parity evidence.

## Inputs

- Feature request, constraints, repository instructions, target GPUI architecture, and file ownership.
- Legacy implementation and access to observe its real behavior. If unavailable, state the precise gap; source inspection, mocks, or screenshots alone are not runtime evidence.

## Workflow

1. Trace user action through domain rules, persistence / side effects, and rendered result. Observe legacy behavior before setting parity criteria.
2. Decompose domain leaves, adapters, and GPUI composition into a dependency DAG. Order leaves first; parallelize only independent tasks with non-overlapping APIs and files.
3. Give concrete function signatures and ownership contracts at boundaries: argument and return types, borrow/ownership, mutation owner, errors, async/runtime, thread affinity, and callers. Define trait signatures only when an evidenced need requires a trait: reuse an existing trait where suitable; otherwise propose the smallest trait and its methods/types. Never invent speculative traits or generalized APIs.
4. Assign exact file/module boundaries and responsibilities; keep domain logic out of view files and follow repository conventions.
5. Specify paired acceptance scenarios using the same initial data, actions, and relevant environment on both real apps. Cite observed legacy outcomes and equivalent observable GPUI results, including persistence or side effects.

## Output

Return **scope/evidence**, **leaf-first tasks and prerequisites**, **signatures/ownership**, **exact file boundaries/owners**, **paired acceptance and gates**, and **risks/escalation**. A worker must be able to start one task without rediscovering behavior, guessing contracts, or editing outside its boundary.

## Required controls

- On every dispatch, actually read this `SKILL.md`; return its path and a role-specific decision receipt, not mere acknowledgment.
- Require `cargo fmt --all -- --check`, Clippy with warnings denied (`cargo clippy --all-targets --all-features --locked -- -D warnings`), relevant `cargo test`, and the same behavior scenarios on both real apps. Never claim a gate passed unless run.
- Unexpected procedure failures must be recorded briefly in `WATCH.md` beside the affected files; this role explicitly permits that entry. Do not log routine failures.
- After two failed reviews, escalate model or replan. Follow the orchestrator's submission/time limits and audit cadence; do not reset or extend them.
- If evidence, ownership, dependency order, or required environment is blocked, report the smallest decision needed; do not fabricate acceptance or start implementation.
