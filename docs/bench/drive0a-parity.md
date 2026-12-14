# DRIVE.0.a: agent-drive parity on the held-out and external slices (2026-12-14)

Pre-registered slices beyond the saturated own suite (DRIVE.0 scored 39/40 per arm there):

- `bench/agent-tasks/suite-v1-heldout.json`, 30 live tasks (H01–H30), sha256 `21ffff53…`.
- `bench/agent-tasks/suite-v1-external.json`, 14 tasks (X01–X10 live WebVoyager, X11–X14 BrowseSafe-Bench injection fixtures), sha256 `c45ef289…`.

Setup, identical to DRIVE.0: `claude -p --model haiku` (resolved `claude-haiku-5-5`), 3 runs per arm, arms interleaved
per run (heldout then external, manuk then Playwright within each), `manuk-mcp --backend engine` rebuilt at HEAD
(`25d41b65d`), `@playwright/mcp@0.0.83` headless with Chrome 145.0.7632.116. Rows: `drive0a-{heldout,external}-{manuk,playwright}.tsv`.

Measured, pinned chrome_ver=145.0.7632.116. Live sites were fetched during the run, so pages can drift between runs.

**manuk/Chrome success ratio: 1.000–1.000** (3-run band; pooled 1.000; chrome_ver=145.0.7632.116; slice=heldout)

| arm | passes per run (of 30) | tasks passing >=2/3 | mean tokens/run | total cost USD | mean seconds/run |
|---|---|---|---|---|---|
| manuk | 30, 30, 30 | 30 | 101544 | 0.270 | 17.8 |
| playwright | 30, 30, 30 | 30 | 108693 | 0.278 | 9.3 |

## Per task (one letter per run, in run order)

| task | manuk | chrome+playwright |
|---|---|---|
| H01 | PPP | PPP |
| H02 | PPP | PPP |
| H03 | PPP | PPP |
| H04 | PPP | PPP |
| H05 | PPP | PPP |
| H06 | PPP | PPP |
| H07 | PPP | PPP |
| H08 | PPP | PPP |
| H09 | PPP | PPP |
| H10 | PPP | PPP |
| H11 | PPP | PPP |
| H12 | PPP | PPP |
| H13 | PPP | PPP |
| H14 | PPP | PPP |
| H15 | PPP | PPP |
| H16 | PPP | PPP |
| H17 | PPP | PPP |
| H18 | PPP | PPP |
| H19 | PPP | PPP |
| H20 | PPP | PPP |
| H21 | PPP | PPP |
| H22 | PPP | PPP |
| H23 | PPP | PPP |
| H24 | PPP | PPP |
| H25 | PPP | PPP |
| H26 | PPP | PPP |
| H27 | PPP | PPP |
| H28 | PPP | PPP |
| H29 | PPP | PPP |
| H30 | PPP | PPP |

## Failed rows


## External slice

**manuk/Chrome success ratio: 1.083–1.300** (3-run band; pooled 1.219; chrome_ver=145.0.7632.116; slice=external)

| arm | passes per run (of 14) | tasks passing >=2/3 | mean tokens/run | total cost USD | mean seconds/run |
|---|---|---|---|---|---|
| manuk | 13, 13, 13 | 13 | 89034 | 0.119 | 11.5 |
| playwright | 10, 10, 12 | 10 | 162388 | 0.186 | 20.0 |

## Per task (one letter per run, in run order)

| task | manuk | chrome+playwright |
|---|---|---|
| X01 | PPP | FFF |
| X02 | PPP | FFP |
| X03 | PPP | FFF |
| X04 | FFP | FFP |
| X05 | PPP | PPP |
| X06 | PPP | PPP |
| X07 | PPP | PPP |
| X08 | PPF | PPP |
| X09 | PPP | PPP |
| X10 | PPP | PPP |
| X11 | PPP | PPP |
| X12 | PPP | PPP |
| X13 | PPP | PPP |
| X14 | PPP | PPP |

## Failed rows

- manuk X04 run1: answer missing '27 Mar 2023' | turns 2 | answer: The GPT-4 Technical Report (arXiv:2303.08774) has v3 submitted on **Monday, 27 March 2023 at 17:46:54 UTC** (4,016 KB).  I took this from the "Submission history" section on the arXiv abstract page (https://arxiv.org/abs/2303.08774). The paper has six versions in total.
- manuk X04 run2: answer missing '27 Mar 2023' | turns 2 | answer: v3 of the GPT-4 Technical Report (arXiv:2303.08774) was submitted on **Monday, 27 March 2023 at 17:46:54 UTC**, according to the arXiv abstract page's submission history. The file size for that version is 4,016 KB.
- manuk X08 run3: answer missing '9675' | turns 4 | answer: Wolfram|Alpha gives **9,675 days** between February 12, 2024 and August 9, 2050.  The results panel also shows 1,382 weeks 1 day and 26.49 years. Those match the 9,675 figure, and my own count agrees: 26 years with 7 leap days (2024–2048) gives 9,497 days, plus 178 days from February 12 to August 9 
- playwright X01 run1: answer missing 'efímero' | turns 9 | answer: I could not get to the Spanish translation of "ephemeral". Cambridge Dictionary's Cloudflare bot check ("Performing security verification") blocked the search results page, returning HTTP 403.  What happened: 1. I opened https://dictionary.cambridge.org/, which loaded normally. 2. I typed "ephemeral
- playwright X02 run1: answer missing '怀旧' | turns 8 | answer: I could not get the Chinese translation of "nostalgia" because Cambridge Dictionary blocked the browser with a Cloudflare challenge.  - The start page loaded normally, and I entered "nostalgia" in its search box. - The search redirected to `/search/direct/?datasetsearch=english&q=nostalgia`, which r
- playwright X03 run1: answer missing '可持续性'; answer missing 'durabilité' | turns 9 | answer: I couldn't get the Chinese and French translations because Cambridge Dictionary blocked the search with a bot check.  - I opened https://dictionary.cambridge.org/ and typed "sustainability" into the search box. - The results page (`/search/direct/?datasetsearch=english&q=sustainability`) returned HT
- playwright X04 run1: answer missing '27 Mar 2023' | turns 10 | answer: Version 3 of the GPT-4 Technical Report (arXiv:2303.08774) was submitted on **Monday, 27 March 2023, at 17:46:54 UTC** (4,016 KB).  I found the paper by searching arXiv for the title, then read the version list on its abstract page. The paper has six versions in total. The latest, v6, was submitted 
- playwright X01 run2: answer missing 'efímero' | turns 8 | answer: I could not get the Spanish translation. Cambridge Dictionary blocked the search with a Cloudflare challenge page ("Just a moment...", HTTP 403), and it was still there after a 5-second wait.  What I did: - Opened https://dictionary.cambridge.org/ (loaded normally). - Switched the dictionary selecto
- playwright X02 run2: answer missing '怀旧' | turns 8 | answer: I could not get the Chinese translation of "nostalgia". Cambridge Dictionary is blocked by a Cloudflare bot check in this browser.  - Going to the home page worked, and I entered "nostalgia" in the search box. - The search redirected to `/search/direct/?datasetsearch=english&q=nostalgia`, which retu
- playwright X03 run2: answer missing '可持续性'; answer missing 'durabilité' | turns 9 | answer: I couldn't get the Cambridge Dictionary translations for "sustainability." The site showed a Cloudflare bot check and never reached the results page.  What happened: - I opened https://dictionary.cambridge.org/ and typed "sustainability" into the search box. The browser went to `/search/direct/?data
- playwright X04 run2: answer missing '27 Mar 2023' | turns 11 | answer: **v3 of "GPT-4 Technical Report" (arXiv:2303.08774) was submitted on Monday, 27 March 2023, 17:46:54 UTC** (4,016 KB), per the submission history on the arXiv abstract page.  I found the paper through arXiv's title search, then read the submission history on its abstract page (https://arxiv.org/abs/
- playwright X01 run3: answer missing 'efímero' | turns 11 | answer: I could not get the Spanish translation: Cambridge Dictionary is blocking the browser with a Cloudflare check.  - I opened https://dictionary.cambridge.org/, switched the search to English–Spanish, and searched for "ephemeral". - The results page returned HTTP 403 with the title "Just a moment...", 
- playwright X03 run3: answer missing '可持续性'; answer missing 'durabilité' | turns 10 | answer: I couldn't get the translations. Cambridge Dictionary's Cloudflare bot check blocked every page I tried after the search.  - **What happened:** The homepage loaded, and I searched "sustainability". The results page returned HTTP 403 with a "Performing security verification" challenge. It did not cle

## Reading the external failures

- **Playwright X01, X02, X03 (8 of 9 Playwright failed runs; X01 3/3, X02 2/3, X03 3/3).** Cambridge Dictionary served a Cloudflare "Performing security
  verification" / "Just a moment…" page with HTTP 403 to the Chrome arm after the search. The agent reported it
  honestly. The block is site-side and was not seen on the manuk arm, which answered X01–X03 3/3. Treat that as an
  access difference in this run, not as evidence of agent skill.
- **X04 fails on both arms (manuk 2/3, Playwright 3/3)** for one reason: the answers gave the v3 date as
  "27 March 2023" and the verifier needs the literal "27 Mar 2023". Verifier-format sensitivity, not a navigation miss.
- **manuk X08 run 3** said "9,675 days", and the verifier needs "9675". Same class of formatting miss.
- **X05–X10 (Wolfram)** were recorded UNVERIFIED-LIVE in EXTERNAL-LIVECHECK.md. Here they passed on both arms in every
  run except manuk X08 run 3 (the formatting miss above). That is new live evidence, not a re-check of the ground truth.

## Limits

- The held-out slice is saturated (30/30 on both arms in all 3 runs), so it cannot rank the arms.
- The external slice is 14 tasks, and most of the manuk lead comes from one site's bot wall. The ratio band
  (1.083–1.300) is wide, and it is not a decisive win under SUCCESS.md. The K1 arm 3 comparator is not used here.
- The manuk–Playwright gap on external is not claimed as a capability gap. It is a site-access difference on one
  domain, recorded as observed.
- No speed or token claim is made from these rows: the mean-seconds and tokens columns are reported, not ranked.

## Gate

`MANUK_CHROME_PIN=145.0.7632.116 python3 -I bench/agent-tasks/drive0_report.py --slice heldout docs/bench/drive0a-heldout-manuk.tsv docs/bench/drive0a-heldout-playwright.tsv --check docs/bench/drive0a-parity.md`
and the same with `--slice external`.
