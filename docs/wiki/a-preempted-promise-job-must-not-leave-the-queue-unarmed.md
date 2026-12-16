# A preempted promise job must not leave the rest of the queue unarmed

> Landed USABLE.1.a.b. Gate: `engine/page/tests/g_preempted_promise_job_stays_bounded.rs` (red with the fix reverted:
> `Page::load` 12.55 s under a 500 ms budget; green 2.09 s). chrome_ver=145.0.7632.116.

## The mechanism

1. `watchdog::interrupt_cb` **disarmed** the deadline (`DEADLINE = 0`) at the moment it terminated a script, so that the
   drain could "still run its final checkpoint". But every drain that sees a cut stops at once and skips that checkpoint,
   so the only JS left under the expired guard was JS nobody bounded.
2. `job_queue::run_jobs` treats a failed promise job as a throw: it clears the exception and **runs the rest of the
   queue**. A watchdog termination arrives there the same way. The checkpoint then drained `queueMicrotask` too, and
   reported success, so the drain did not even know it had been cut.

Together: a cut that landed inside a promise job left every later job, and any self-rescheduling microtask chain one of
them started (React's scheduler is one), running at 100 % CPU with no clock. This is the >2 min post-PREEMPT spin seen
on login.yahoo.com in ~2 of 9 runs (docs/sprint/USABLE1a.md item 4).

## The fix

- The deadline stays armed until the owning `ScriptDeadline` drops; the watchdog keeps requesting interrupts, so anything
  still running under an expired guard is cut within one 20 ms poll. The next phase arms a fresh guard, as before.
- `run_jobs` stops on a watchdog cut (the remaining jobs stay queued for the next checkpoint, under a fresh budget;
  the gate asserts they still run).
- `microtask_checkpoint` returns `Err` when the watchdog fired, so `preempt_aware` stops the drain; the final checkpoints
  are wrapped in `preempt_aware` so a cut there is not reported as a page error.

## Measured

`manuk render https://login.yahoo.com/ --gui-path`, 10 consecutive runs with the fix: all < 20 s (see the JOURNAL line for
USABLE.1.a.b). Yahoo itself no longer PREEMPTs after USABLE.1.a.a, so the deterministic fixture is the gate that can go red.
