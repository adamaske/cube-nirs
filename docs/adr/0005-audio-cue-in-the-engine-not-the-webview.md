---
status: accepted
---
# The audio cue is played by the Rust engine process, not by the webview

NIRwizard plays its cue with Web Audio in the frontend so a headless backend needs no audio device. This project's guarantee is the opposite: the session must keep cueing even with every window closed, and the cue's offset from the marker must not depend on a JS event loop or WebView2's autoplay policy. So the beep is rodio 0.22 (playback feature only) on a dedicated `audio-cue` thread created at first arm, driven by a non-blocking `try_send` from the session thread; a missing device degrades to silence with a warning. Research in `docs/research/audio-cue.md`; decided in #14.
