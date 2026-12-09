# Every font context in a process shares one system-font table

*W7.P2.b. A tiny agent page held three private copies of the scanned system fonts (session, page, thread-local scratch), about 0.8 MB each.*

## The gap

`FontContext::new` cloned (or, without a pre-forked parent, re-scanned) the `fontdb::Database` for every context. A single engine process builds three contexts for one page, so the font directory walk and the face table were paid three times.

## The rule

`FontContext` holds an `Arc<fontdb::Database>` taken from one lazy process-wide scan (`WARM_FONTS.get_or_init`). The only mutators are the two webfont-registering paths, which go through `Arc::make_mut`, so a page that registers a webfont gets its own copy and every other context keeps the shared table.

## Measured

Tiny form page, N=5 agents, PSS per agent (chrome_ver=145.0.7632.116): proc arm 14.15 [14.09-14.19] -> 13.75 [13.69-13.77] MB; zygote arm 12.79 -> 12.59 MB. Bands disjoint. The remaining floor is the SpiderMonkey prelude stencil cache (W7.P2.b.a). See docs/sprint/w7/p2/ATTRIBUTION.md section 6.
