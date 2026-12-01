# Folder browser, multi-copy, and disk sort

**Status:** Approved 2026-11-30 (“let's go”, including max folder depth)

Either pane is a disk image or a Mac folder of `.efe` / `.efa` files and subfolders. Shift-click and Command-click select many rows in the current directory. **Copy to destination** writes that selection onto the other pane’s disk.

A folder is created on the destination, then everything inside it, including nested folders. A file’s catalog name is the 12-character text after `File:` in the Giebler header when that header exists. Otherwise it is the filename stem, letters uppercased, cut to 12 characters. A name already present gets a `~N` suffix that still fits in 12 characters. A directory that already holds 38 entries stops that branch, and the status line names it.

Folder depth is counted from the root. ASR-10 allows 11 folders. EPS and EPS-16 Plus allow 5. A file may sit inside the deepest folder. A folder that would go deeper is not created. Images this app formats are ASR-10, so the window uses 11 unless a later check marks the disk as EPS.

Sorting by name rewrites the current directory’s slot order. On the root, the file already in slot 5 stays there. Bank path rewrite still runs for disk-to-disk bank copies when the checkbox is on. Files that came from a Mac folder are copied as stored.
