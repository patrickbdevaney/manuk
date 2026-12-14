# MATURITY-PATH — the finite path to a finished browser

**Navigation/synthesis doc.** The governing definition of "done" is the OPERATOR DIRECTIVE at the top of
docs/research/WAVE3-SYNTHESIS.md (2026-12-14); this page maps it concisely. Canonical sources it unifies:
WAVE3-SYNTHESIS.md (north star + directive), docs/loop/HORIZON.md (phase vision),
DAILY-DRIVER-CERTIFICATION.md, docs/wiki/the-agent-drive-loop.md, and the frozen task suite (node R0.2).

## What manuk is
An **agent-first browser that a human also wants to use.** Not another Chromium clone chasing pixels — a
browser whose first-class user is an agent driving the real web, that a person can also daily-drive
comfortably. The thing explicitly killed: the long tail of CSS-parity-perfect placement.

## The finish line — three finite legs
Completion is a finite, shippable milestone, not a feeling. Work the ring-0 nodes DRIVE.*, GUI.*, USABLE.*.

| leg | the bar | ratchet / teeth |
|---|---|---|
| **1. DRIVE** (primary) | agent task-success **>= 0.90x Chrome+Playwright** on the frozen 40-task suite | fix the largest *task-failure* cause per tick; capability pulled by real failures; cosmetic causes parked |
| **2. GUI** (good-enough) | tabs, omnibox, back/fwd/reload/stop, find, downloads, history, bookmarks, zoom — each **usable + snappy** | a FINITE checklist (docs/loop/GUI-CHECKLIST.md), not a ratchet; good-enough, not pixel-perfect |
| **3. USABLE** (bounded floor) | human corpus **broken <= 10%** (a person can read/navigate/act) | **HARD STOP at "usable"** — no usable->pixel-perfect, no CSS-parity micro-diffs; SAFE/fuzz gate stays green |

## What is NOT part of "done" (post-completion or out of scope)
- The SHAPE/POSITION render-fidelity-to-95% burndown and the CSS-parity placement tail — **stopped.**
- Cosmetic-only causes (do not change what can be observed/read/reached/driven) — **parked, never worked.**
- Later HORIZON phases (agentic automation API, agent harness, consumer prompt-to-action GUI, deep perf,
  security hardening) — real, but they come *after* this milestone ships.

## Why this is token-cheap and direct
Every pending node is haiku or sonnet (zero Opus). The re-aim is by *selection*: the three ring-0 pri-0
ratchets outrank the ring-1 visual-fidelity queue, so the loop pivots without deleting prior work. The one
rule to hold: every tick spends on DRIVE, GUI, or USABLE above, on a cheap model, with the cosmetic tail
parked.
