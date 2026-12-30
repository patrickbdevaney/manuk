# An idle page cannot grow the awaited text

`wait_for` polled until its timeout even when nothing on the page could change it: an agent that asked for a label the
page had already replaced sat for 15 s (A6 late task, rep 3). The engine owns every queue that can change a page, so it
can answer the question a CDP client has to guess at: **is anything still coming?**

`Page::is_idle` is true only when there is no timer at any delay, no fetch owed, no script-requested navigation or
`<meta refresh>`, no injected script or image `load` waiting, in the document and every frame; `AgentBrowser::is_idle`
adds "no open WebSocket". `wait_for` then returns `not present, page idle` after two such polls.

Two choices that are deliberate:

- **Any timer counts**, not only those inside the settle horizon (`SOON_MS`). Each poll opens the virtual clock
  further, so a 9 s timer does fire under a waiting agent; calling the page idle would lose its text.
- **Unsure means busy.** A wrong "busy" costs a timeout the agent already paid; a wrong "idle" tells it something false.

A page with an analytics `setInterval` therefore never returns early. The Chrome backend answers "cannot tell".
