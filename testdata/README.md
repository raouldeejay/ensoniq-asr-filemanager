# Test fixtures

Synthetic and tiny headers live in integration tests. **Do not commit multi‑MB library images.**

For manual runs on this machine, full assets are under:

- `/Users/raoul/Library/Mobile Documents/com~apple~CloudDocs/Ensoniq ASR files/ASR353OS.EFA` — Giebler EFA (OS single-file header)
- `/Users/raoul/Library/Mobile Documents/com~apple~CloudDocs/Ensoniq ASR files/floppy.img` — Translator 7 virtual floppy (text prefix before Ensoniq payload)
- Same folder: `zuluscsi.ini`, `ASR10353.EDA`, `BLADERUTGER.[03].EFE`, EPS/WAVEBOY libraries (see design spec)

If iCloud paths time out, tests fall back to embedded byte prefixes matching the markers documented in the implementation plan.