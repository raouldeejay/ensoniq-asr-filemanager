# File types, folder color, read-only HFE

Approved 2026-11-30.

## Types

Directory listings name the Ensoniq type byte. Bytes `0x00`–`0x09` keep their current names, and a directory stays `dir` on the wire so navigation is unchanged. The window shows that as **folder**.

Extended bytes seen in Waveboy and the same family:

| Byte | Label |
|------|--------|
| `0x17` | eps-16 bank |
| `0x18` | effect |
| `0x1A` | eps-16 song |
| `0x1D` | asr song |
| `0x1E` | asr bank |
| `0x21` | effect |

Anything else stays `other`. A Mac folder of `.efe` / `.efa` shows the same label from the Giebler type byte.

## Color

The type cell and a short bar on the name use one quiet color per kind: folder, instrument, bank (including EPS-16 and ASR banks), effect, sequence, song (including EPS-16 and ASR songs), OS, macro. Selection stays the existing blue.

## HFE

`HXCPICFE` opens read-only. The decoder turns ISO/IBM MFM tracks into a raw floppy image (block = cylinder × sides × sectors-per-track + head × sectors-per-track + sector) and lists that image. Copy onto an `.img` uses the decoded file. Remove, sort, and format do not write the `.hfe`. `HXCHFEV3` is refused with a clear error.
