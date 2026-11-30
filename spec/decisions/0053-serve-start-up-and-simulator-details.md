# 0053 — Start-up lines of serve and details of the simulator

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

The review of #67 (PR #75) found visible behaviors the implementation had settled itself: the
other start-up failure lines, the door off by default, the test issuer not advertised, attribute
names that collide with registered claims, the simulator without keys of the test issuer, and a
token file that is not UTF-8. They are adopted as written in the code. Two cases are changed: a
stop signal that cannot be awaited, and a door that stops by itself, exit 1 with a fixed line
instead of 0.
