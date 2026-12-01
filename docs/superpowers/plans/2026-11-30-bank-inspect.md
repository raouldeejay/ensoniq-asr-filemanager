# Bank path inspection

**Goal:** Show the nine file pointers in a selected bank and the name each slot chain resolves to on this disk.

**Out of scope:** Writing new pointers. Macros, effects, sequences, and songs have no folder map.

**Interface:** `inspect_bank_paths(vol, dir, index) -> BankInspection` with `this_device`, `this_disk` (7 characters of the volume label), and nine tracks. A track with an empty slot chain is empty. A chain that walks from the root to a file sets `resolved` to the names joined by ` / `.

**UI:** **Bank paths** on a disk pane. One selected bank (`bank`, `eps-16 bank`, `asr bank`) fills a panel. Anything else explains why in the status line.
