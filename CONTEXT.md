# cube-nirs

Rubik's Cube re-learning tracked with fNIRS (prefrontal + occipital). One context: running a recording session and keeping its record.

## Language

### The experiment

**Session**:
One sitting of a subject: a fixed number of trials bracketed by `SESSION_START` and `SESSION_END` markers, recorded as one JSON log and one row in `sessions.csv`.

**Trial**:
One scrambled-cube solve inside a session: rest, planning, solving, rest, and (except after the last) a break. One row in `solves.csv`.

**Block**:
One phase of a trial: `rest_pre`, `plan`, `solve`, `rest_post`, `break`. Timed blocks end on the engine clock; self-paced blocks end on an advance.
_Avoid_: stage, step

**Advance**:
The command that ends a self-paced block. Carries the state it believes it is ending; a mismatch is rejected.
_Avoid_: next, continue

**DNF**:
A solve flagged as not properly solved. Recorded as a marker and a flag on the trial.

**Marker**:
One integer code pushed on the LSL stream at a block boundary, with its wall-clock and LSL-clock timestamps.
_Avoid_: trigger (only in the file name `triggers.json` and the LSL stream name), event

**Trigger table**:
The ordered list of marker codes, names and meanings in `protocol/triggers.json`.

**Scramble**:
The move sequence the subject applies before a trial, generated from the session seed.

### The app

**Engine**:
The pure state machine that turns clock readings and controls into effects. Owns no clock, file, outlet or audio.

**Driver**:
The session thread: runs the engine on real clocks and executes its effects (marker push, save, beep, emit).

**Control panel**:
The experimenter's window (`main`): setup zone, live zone, controls, dashboard tab.

**Subject display**:
The fullscreen window on the second monitor (`subject`) showing only what the subject may see.
_Avoid_: subject view, stimulus window

**Dashboard**:
The read-only tab listing past sessions and solves.

**Project directory**:
The folder the app reads and writes session data in (`logs/`, `data/`); on the acquisition PC, the git checkout.
_Avoid_: data dir, output folder

**Arm**:
Create a session: open the LSL outlet, validate the project directory, show the first scramble, enter `configured`. Nothing is recorded until the first advance.

**Snapshot**:
The full current state of a session as sent to the windows.

**Outlet**:
The LSL stream the markers are pushed on (`Trigger`, type `Markers`, int32).

**Cue**:
The 1 kHz beep that tells the subject a timed rest has ended.
_Avoid_: beep (in prose), tone
