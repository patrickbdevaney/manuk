# A text run shares its style with the runs that look alike

> FL.P1.16.a. Gate: `bench/conc/fl_p1_16a/gate.py` (captures from `bench/conc/fl_p1_12/run.py`, `/heavy`, 3 runs per binary,
> chrome_ver=145.0.7632.116): layout boxes 1.90 -> 1.40 MB (1,994,224 -> 1,466,272 B), peak Pss_Anon 29.66 -> 28.72 MB,
> observation digest equal. Red on the pre-change binary against itself. Before/after tables: `docs/sprint/fl/p1-16a/`.

## The layout

`TextFragment` was 176 B: an ~80 B `TextStyle` and a 24 B `String` in every run. `style` is now an `Arc<TextStyle>` from
`share_style` (a per-thread list of the 64 most recently created styles), `text` is a `Box<str>`, and `vertical` is boxed.
The struct is at most 88 B, so the `Vec` of a one-run box fits a 96 B malloc chunk instead of 192 B.

Change a run's style with `TextFragment::restyle`, which leaves the runs sharing it alone. `Arc::make_mut` would give
every restyled run its own copy.

## Reading the heap report after a change like this

`report.py` counts resident bytes. The 278 KB `FontContext` boxes are mostly untouched zero pages, so whether one lands on
already-resident free memory moves ~0.5 MB between "text shaping + fonts" and "malloc free/retained". Judge the
total as well as one holder.
