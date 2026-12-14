# Human-GUI checklist (sprint node GUI.0, 2026-12-14)

The bar is **good enough to daily-drive, not pixel-perfect**. The list is **closed**: GUI.1 lands these
items one per tick and is done when every row is `have`. It does not grow as items get close.

- **have**: usable today. **rough**: exists, but a normal user would trip on it. **missing**: not there.
- **Evidence** `probe` = observed in the real window by `python3 scripts/gui_probe.py` (Xvfb, software
  Vulkan, real X input, throwaway profile, default in-process mode); `code` = read in `shell/src/`, not
  run; `gdb` = backtrace of the stuck process.
- Not covered: `MANUK_ISOLATE=1` tabs, HiDPI, IME, screen readers. **Speed was not measured**, so no row
  says anything is fast; "snappy" is still open for every item.

## Fix first (they lose work, hang or mislead)

| ID | Item | Status | What happens now | Done when | Evidence |
|---|---|---|---|---|---|
| N1 | Form submit does not hang | have | Enter in any form, password field or not, opens the OS keyring (`offer_save_prompt` -> `vault::open`). On a locked keyring the UI thread blocks in the unlock prompt and no key or repaint gets through. | A form with no password field never touches the keyring, and no keyring call blocks the UI thread. | gdb, probe |
| N2 | Omnibox typing replaces the URL | have | Ctrl+L or a click on the field selects the whole URL (drawn highlighted); the first typed text, paste or Backspace replaces it. Was: typing `zz` on `/a` loaded `/azz`. | Focusing the field selects all, so typing replaces it. | probe (`GUI_PROBE_ONLY=n2`) |
| N3 | Per-tab history | have | Each tab keeps its own back/forward stack, swapped in on a tab switch: Back in a new tab never loads another tab's page, and the other tab's Back still works. Was: Back in a new tab loaded the first tab's page. | Back/Forward only walk the current tab's own entries. | probe (`GUI_PROBE_ONLY=n3`) |
| N4 | Tabs survive a crash | missing | The session is written only on quit or window close: after SIGKILL every tab is gone. | Tabs are saved on open, close and navigate. | probe |
| N5 | Load error page | missing | Connection refused leaves a blank white page; the error goes only to stderr. | An error page names the URL and reason, and Reload retries. | probe |
| N6 | Loading indicator | missing | The page goes blank while a load is in flight, with nothing to say it is loading. | The old page stays up (or a spinner shows) until the new one arrives. | probe |

## Tabs

| ID | Item | Status | What happens now | Done when | Evidence |
|---|---|---|---|---|---|
| T1 | Open tab | have | `+`, Ctrl+T and the menu open a blank tab with the address field focused. | - | probe |
| T2 | Close tab | have | The `x` button and Ctrl+W work; closing the last tab leaves a blank one. | - | probe |
| T3 | Switch tabs | rough | Click and Ctrl+Tab work; Ctrl+1..9 does nothing. | Ctrl+1..8 picks that tab, Ctrl+9 the last. | probe |
| T4 | Reorder tabs | missing | Dragging a tab only focuses one; order never changes. | Drag moves a tab and the order is restored on relaunch. | probe |
| T5 | Reopen closed tab | missing | Ctrl+Shift+T opens a blank tab. | It reopens the last closed tab, repeatedly. | probe |
| T6 | Restore session | rough | Tabs come back after a clean quit, but a launch with no URL focuses a blank tab, not the one you were on. | Relaunch restores tabs with the previous one focused and no extra blank tab. | probe, code |
| T7 | Tab titles | rough | After Back/Forward or an instant (prewarmed) click the tab keeps the previous page's title. A blank tab reads `…`. | The title always matches the page; a blank tab reads "New Tab". | probe |
| T8 | Many tabs | rough | Tabs stop shrinking at 90 px and the rest run off the window with no way to scroll to them. | Every open tab can be reached with the mouse. | code |

## Address bar and navigation

| ID | Item | Status | What happens now | Done when | Evidence |
|---|---|---|---|---|---|
| O1 | URL or search | have | Hosts navigate and words search DuckDuckGo Lite; the engine is a setting with no UI. | - | code |
| O2 | Editing in the field | rough | Append, Backspace and paste only: no cursor, selection or word delete; Ctrl+C copies the page selection. | Arrows, Home/End, selection, copy and Ctrl+Backspace work. | code |
| O3 | Suggestions | rough | History and bookmarks are listed and clickable; arrow keys cannot pick one (they scroll the page). | Up/Down selects and Enter opens the selection. | code, probe |
| B1 | Back / forward | rough | Buttons and Alt+arrows navigate; the buttons grey out by whether a page is shown, not by whether there is history; Alt+arrows refetch where the buttons restore instantly. See N3. | Buttons reflect history; keys and buttons behave the same. | probe, code |
| B2 | Reload | have | Button, Ctrl+R and F5 refetch the page. | - | probe |
| B3 | Stop loading | missing | No button, and Esc does not cancel a load. | Esc and a button cancel, leaving the old page. | probe |

## Find, downloads, history, bookmarks, zoom, menus

| ID | Item | Status | What happens now | Done when | Evidence |
|---|---|---|---|---|---|
| F1 | Find in page | rough | Ctrl+F highlights, counts, and Enter / Shift+Enter step; the drawn arrows are not clickable, and paste and Ctrl+G do nothing. | Arrows click, paste and Ctrl+G work. | probe, code |
| D1 | Download a file | rough | The file is saved, but nothing on screen says so at the moment (no notice, no progress, no cancel). | A visible notice on start and finish, with cancel for a long one. | probe, code |
| D2 | Downloads list | rough | Menu shows names and paths and persists; entries cannot be opened, and any click closes it. No Ctrl+J (that is the agent). | Click opens the file or its folder; Ctrl+Shift+J or similar opens the list. | probe, code |
| H1 | History | rough | Visits persist and rank suggestions; the menu item shows only 8 top entries, no Ctrl+H, no search by date, no clearing. | Ctrl+H lists history, searchable, with "clear history". | probe, code |
| M1 | Add a bookmark | have | The star and Ctrl+D toggle, show state, and persist. | - | probe |
| M2 | Browse bookmarks | missing | No list, bar or manager: a bookmark is reachable only by typing part of it. | A list you can open, click and delete from. | code |
| Z1 | Zoom | have | Ctrl +/-/0, buttons and menu; remembered per site. | - | probe, code |
| C1 | Context menu | missing | Right-click does nothing except spelling suggestions in a text field. | A menu with back, reload, copy, paste, open link in new tab, copy link. | probe, code |

## Using a page

| ID | Item | Status | What happens now | Done when | Evidence |
|---|---|---|---|---|---|
| P1 | Open link in new tab | missing | Middle-click does nothing; Ctrl+click and `target=_blank` load in the same tab. | All three open a new tab. | probe, code |
| P2 | Typing in page fields | rough | Text is only appended or backspaced: Left then `b` after `ac` submits `acb`. No Delete, selection or click-to-place. | Caret movement, selection and Delete work in inputs and textareas. | probe |
| P3 | Dropdowns (`<select>`) | missing | Clicking one does nothing. | It opens and a choice is submitted. | code |
| P4 | File upload | missing | `<input type=file>` ignores clicks. | A picker or a path prompt attaches a file. | code |
| P5 | Keyboard scrolling | rough | Arrows and Page Up/Down scroll; Space, Home and End do nothing. | All of them scroll. | probe, code |

## Order for GUI.1

N4, N5, N6, P1, P2, P3, C1, B3, T3, T5, T6, T7, O2, O3, B1, P5, F1, D1, D2, H1, M2, T4, T8, P4.
