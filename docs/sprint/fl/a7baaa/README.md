# FL.A7.b.a.a.a — which tool call triggers the pw-proc HTTP 400 at reasoning_effort=low

chrome_ver=145.0.7632.116, model openai/gpt-oss-20b, reasoning_effort=low, temperature 0.

The earlier residual-low run kept trajectories only for passing runs, so no failing pw-proc history existed to replay.
`bench/conc/a7baaa_capture.py` re-ran pw-proc (9 runs, cap/) and saved the full request body of every 400 (bad/):
1 of 9 hit "Parsing failed" (form rep 2, 4th request, 25 Playwright tool schemas, 3 prior tool calls).
`bench/conc/a7baaa_replay.py` replays that request, removing one tool schema at a time (replay.tsv, replay3.tsv).

Results:
- baseline (no removal): 400 on 3 of 3 replays (deterministic).
- 25 single removals, 1 replay each: 20 clear the 400, 5 still 400 (browser_network_requests, browser_network_request,
  browser_run_code_unsafe, browser_click, browser_drag).
- 3-replay confirmation: browser_close 3/3 clear; browser_hover 2/2 clear then the key hit its request cap (browser_tabs,
  browser_find, browser_type not confirmed 3x).
- Cleared removals include tools never called in the history (browser_close, browser_hover), so no specific schema is the trigger.

Conclusion: the 400 is a sampling fragility of the model on this exact prompt, flipped by almost any change to the tool list
(20 of 25 removals), not by one tool's schema. The gate's literal green condition is met (browser_close clears 3/3) but is
non-specific; it is not evidence that browser_close's schema is at fault. Only one failing history was captured (n=1).
