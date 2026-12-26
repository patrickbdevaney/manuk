# A cover timer keeps the clock open

## An anti-flicker cover whose timer has not run keeps the settle clock open

BlueConic's `html>body{opacity:0}` is removed by the page's own timer. When the load drain is cut short (stressed run) or the timer lies past the settle's three 600 ms slices, the page painted blank. `settle_async` now opens the virtual clock further (<=10 x 1 s, <=2.5 s wall, outside the settle budget) while html/body computed opacity is 0 and a timer is armed. Fixture: `usable_1baaadbaaaaa_cover_timer_runs_before_paint` (8 s timer; red with the guard off).
