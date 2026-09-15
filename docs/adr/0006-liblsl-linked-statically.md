---
status: accepted
---
# liblsl is linked statically through the `lsl` crate

The `lsl` crate (0.1.1, liblsl 1.13.1, protocol 110, the same dependency NIRwizard ships) builds liblsl from vendored source with CMake and links it statically, so no DLL is bundled. Constraints not visible in the code: the build machine needs CMake ≥ 3.12 and the MSVC C++ toolchain; `lsl-sys` hard-codes `/MD`, so `crt-static` must never be enabled and the acquisition PC needs the VC++ Redistributable; the `StreamOutlet` is `!Send`, so it is created, used and dropped on the session thread via a `Send` factory closure. Research in `docs/research/lsl-from-rust.md`; decided in #3 and #15.
