# Manual checklist — control panel & subject display

The frontend is deliberately too thin to carry logic, so it is verified by
hand before a recording day. Run the installed app (or `npm run tauri dev`)
with two monitors and walk through a dry run: tick "no LSL (dry run)" and
leave "no beep" unticked so the cue is heard.

## Control panel — Session tab

- [ ] The project directory shows the resolved absolute path; Choose… changes
      it and survives an app restart; an unwritable folder shows the error and
      disables ARM SESSION.
- [ ] Session number prefills from `data/sessions.csv` and updates when the
      subject changes; typing a session number stops the auto-prefill.
- [ ] LSL status line reads "outlet support built in" on a release build.
- [ ] With no audio output device, arming shows the amber "cues will be
      silent" note and the session still runs.
- [ ] ARM SESSION → banner shows READY with the first scramble; the same
      scramble appears in the JSON log afterwards.
- [ ] Unticking "no LSL" with LSL blocked (e.g. firewall) refuses to arm and
      shows "could not create LSL outlet: liblsl could not open a socket …".
- [ ] START SESSION button and Space both advance; two rapid presses produce
      one advance plus a logged rejection in the event log.
- [ ] REST countdowns tick down (~5 Hz) and match the configured durations;
      the cue sounds once at the end of REST pre, once after REST post, twice
      after the last trial.
- [ ] DNF button and `d` work only during SOLVE; the ✓ appears and the trial
      row turns red when completed.
- [ ] ABORT asks for confirmation; cancel does nothing; confirm pushes the
      ABORT marker and ends the session.
- [ ] Trial table fills in live (plan_s, solve_s, DNF, break_s).
- [ ] Reload the window (Ctrl+R) mid-session: it re-seeds from the snapshot
      and the session is unaffected.
- [ ] Switching to the Dashboard tab and back mid-session keeps the live view;
      Space does nothing while the Dashboard tab is showing.

## Subject display control

- [ ] The monitor list names both monitors and marks the primary one.
- [ ] Show places the subject display fullscreen on the chosen monitor with no
      cursor; Hide hides it; Show again restores it without a flash.
- [ ] With one monitor connected, the note says so and nothing covers the
      control panel at startup.

## Subject display window

- [ ] REST (pre/post): static fixation cross on mid-grey; no numbers, no motion.
- [ ] PLAN / SOLVE: single static word; background luminance unchanged.
- [ ] BREAK: scramble in large type, whole elapsed seconds, big ADVANCE button.
- [ ] Advance-source mode: in `experimenter` mode no buttons appear and Space
      on the subject display does nothing; in `subject`/`both` mode buttons
      appear during PLAN ("press at first turn"), SOLVE ("press when cube is
      down"), BREAK, and Space advances exactly one block.
- [ ] Touch on the subject button advances exactly one block (the mouse
      cursor is hidden on this window by design).
- [ ] DONE shows "Session complete."; no flashes or layout shifts between states.
- [ ] Alt-F4 on the subject display only hides it; the session continues.

## Dashboard tab

- [ ] Sessions table lists `data/sessions.csv`; clicking a date opens the
      marker timeline and per-trial breakdown from the JSON log.
- [ ] Trend chart shows solve and plan series; DNF trials marked with ✕.
- [ ] Opening the dashboard during a live session does not disturb it.

## App lifecycle

- [ ] Closing the control panel while idle closes the subject display and
      exits the app.
- [ ] Closing the control panel while live asks "Abort it and quit?"; Keep
      running leaves everything untouched; Abort and quit pushes ABORT, the
      JSON log and `sessions.csv` row are written, and the app exits.
