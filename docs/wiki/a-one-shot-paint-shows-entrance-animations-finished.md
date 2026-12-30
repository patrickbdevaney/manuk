# A one-shot paint shows entrance animations finished; load shows their first frame

`manuk render` paints one frame and has no frame loop. An entrance animation written as
`base transform: translateY(40px)` + `animation: rise 400ms 200ms both` then paints its
back-filled first frame: office.com's headline sat 40px low over its subtitle (FL.H1.10.b).

Two views are needed, and one clock value cannot serve both:

- **At load** every animation is on its first frame. A page's own scripts read this, as in Chrome
  (FL.P1.8.b).
- **At the paint of a one-shot render** an animation that fills forwards, is not paused, has a
  non-negative delay, a finite count and ends within 10 s is sampled past its end
  (`Page::show_finished_animations` -> `animation::set_finished_view`).

It is a separate step, not a change to the static clock, for two reasons: a script must not see the
end state during load, and a stylesheet applied after settle starts its animations at time zero even
on a page whose live clock has already run.

Not covered: the agent's screenshot path does not call it yet (FL.H1.10.b.a). A window does not need
it: it ticks and plays the animation.

Gate: `engine/page/tests/fl_h110b_filled_animation_end.rs`.
