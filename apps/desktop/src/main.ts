import {
  api,
  pickFile,
  pickNewImage,
  type BankMapRow,
  type BootMetaRow,
  type TransferRow,
  type VolLsJson,
} from "./api";

type PaneId = "left" | "right";

type HostRow = { name: string; path: string; is_dir: boolean; file_type: string };

type PaneState = {
  label: string;
  imagePath: string | null;
  sourcePath: string | null;
  cardDir: string | null;
  dirPath: string[];
  listing: VolLsJson | null;
  bootMeta: BootMetaRow | null;
  selectedIndex: number | null;
  selectedIndexes: number[];
  hostRoot: string | null;
  hostPath: string | null;
  hostEntries: HostRow[] | null;
  selectedPaths: string[];
  writePolicy: string | null;
  scsiId: number | null;
};

function emptyPane(label: string): PaneState {
  return {
    label,
    imagePath: null,
    sourcePath: null,
    cardDir: null,
    dirPath: [],
    listing: null,
    bootMeta: null,
    selectedIndex: null,
    selectedIndexes: [],
    hostRoot: null,
    hostPath: null,
    hostEntries: null,
    selectedPaths: [],
    writePolicy: null,
    scsiId: null,
  };
}

const state = {
  left: emptyPane("Source"),
  right: emptyPane("Destination"),
};

function el<T extends HTMLElement>(sel: string): T {
  const node = document.querySelector(sel);
  if (!node) throw new Error(`missing ${sel}`);
  return node as T;
}

function setStatus(msg: string, isError = false) {
  const bar = el<HTMLElement>("#status-bar");
  bar.textContent = msg;
  bar.classList.toggle("error", isError);
}

async function refreshPane(pane: PaneId) {
  const p = state[pane];
  if (p.hostPath) {
    try {
      p.hostEntries = await api.hostLs(p.hostPath);
      p.listing = null;
      p.bootMeta = null;
      renderPane(pane);
    } catch (e) {
      setStatus(`${pane}: ${e}`, true);
    }
    return;
  }
  if (!p.imagePath) {
    p.hostEntries = null;
    renderPane(pane);
    return;
  }
  try {
    p.listing = await api.volLs(p.imagePath, p.dirPath);
    p.bootMeta =
      p.dirPath.length === 0 ? await api.bootMeta(p.imagePath) : null;
    renderPane(pane);
  } catch (e) {
    setStatus(`${pane}: ${e}`, true);
  }
}

function capacityClassWarn(klass: string): string {
  if (klass === "warn_large") return "warn";
  if (klass === "refuse_or_confirm") return "danger";
  return "";
}

function renderPane(pane: PaneId) {
  const p = state[pane];
  const root = el<HTMLElement>(`#pane-${pane}`);
  const pathEl = root.querySelector(".pane-path")!;
  const metaEl = root.querySelector(".pane-meta")!;
  const tbody = root.querySelector("tbody")!;

  pathEl.textContent = p.hostPath ?? p.sourcePath ?? p.imagePath ?? "(no volume)";
  const parts: string[] = [];
  if (p.hostPath) parts.push("folder");
  if (p.writePolicy) parts.push(`policy: ${p.writePolicy}`);
  if (p.listing) {
    parts.push(`entries ${p.listing.used}/${p.listing.max}`);
    if (p.listing.presentation_badge && p.dirPath.length === 0) {
      parts.push(`presentation: ${p.listing.presentation_badge}`);
    }
  }
  if (p.bootMeta) {
    parts.push(`OS: ${p.bootMeta.os_present ? "present" : "absent"}`);
    for (const a of p.bootMeta.advisories) parts.push(`⚠ ${a}`);
  }
  metaEl.textContent = parts.join(" · ");
  metaEl.className = "pane-meta";

  tbody.innerHTML = "";
  if (p.hostPath && p.hostEntries) {
    p.hostEntries.forEach((entry, row) => {
      const tr = document.createElement("tr");
      if (p.selectedPaths.includes(entry.path)) tr.classList.add("selected");
      tr.dataset.path = entry.path;
      tr.dataset.type = entry.file_type;
      tr.innerHTML = `
        <td></td>
        <td>${escapeHtml(entry.name)}</td>
        <td>${typeLabel(entry.file_type)}</td>
        <td></td>
        <td></td>
      `;
      tr.addEventListener("click", (ev) => selectHost(pane, row, ev));
      tr.addEventListener("dblclick", async () => {
        if (entry.is_dir) {
          p.hostPath = entry.path;
          p.selectedPaths = [];
          await refreshPane(pane);
          return;
        }
        if (entry.file_type === "image") {
          await openPathOnPane(pane, entry.path);
        }
      });
      tbody.appendChild(tr);
    });
    renderHostCrumbs(pane);
    return;
  }
  if (!p.listing) return;

  for (const entry of p.listing.entries) {
    const tr = document.createElement("tr");
    if (p.selectedIndexes.includes(entry.index)) tr.classList.add("selected");
    if (entry.is_presentation_slot) tr.classList.add("slot5");
    tr.dataset.index = String(entry.index);
    tr.dataset.type = entry.file_type;
    tr.dataset.name = entry.name;
    tr.innerHTML = `
      <td>${entry.index}</td>
      <td>${escapeHtml(entry.name)}</td>
      <td>${typeLabel(entry.file_type)}</td>
      <td>${entry.size_blocks}</td>
      <td>${entry.badge ? escapeHtml(entry.badge) : entry.is_presentation_slot ? "#5" : ""}</td>
    `;
    tr.addEventListener("click", (ev) => selectDisk(pane, entry.index, ev));
    tr.addEventListener("dblclick", async () => {
      if (entry.file_type === "dir" && entry.name) {
        p.dirPath = [...p.dirPath, entry.name];
        p.selectedIndexes = [];
        p.selectedIndex = null;
        await refreshPane(pane);
      }
    });
    tbody.appendChild(tr);
  }

  const crumbs = root.querySelector(".breadcrumbs")!;
  crumbs.innerHTML = "";
  const rootCrumb = document.createElement("button");
  rootCrumb.type = "button";
  rootCrumb.textContent = "ROOT";
  rootCrumb.addEventListener("click", async () => {
    p.dirPath = [];
    await refreshPane(pane);
  });
  crumbs.appendChild(rootCrumb);
  p.dirPath.forEach((seg, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = seg;
    b.addEventListener("click", async () => {
      p.dirPath = p.dirPath.slice(0, i + 1);
      await refreshPane(pane);
    });
    crumbs.appendChild(b);
  });
}

function selectDisk(pane: PaneId, index: number, ev: MouseEvent) {
  const p = state[pane];
  const indexes = p.listing?.entries.map((e) => e.index) ?? [];
  if (ev.shiftKey && p.selectedIndex !== null) {
    const a = indexes.indexOf(p.selectedIndex);
    const b = indexes.indexOf(index);
    if (a >= 0 && b >= 0) {
      const [lo, hi] = a < b ? [a, b] : [b, a];
      p.selectedIndexes = indexes.slice(lo, hi + 1);
    }
  } else if (ev.metaKey || ev.ctrlKey) {
    p.selectedIndexes = p.selectedIndexes.includes(index)
      ? p.selectedIndexes.filter((i) => i !== index)
      : [...p.selectedIndexes, index];
  } else {
    p.selectedIndexes = [index];
  }
  p.selectedIndex = index;
  renderPane(pane);
}

function selectHost(pane: PaneId, row: number, ev: MouseEvent) {
  const p = state[pane];
  const paths = p.hostEntries?.map((e) => e.path) ?? [];
  const path = paths[row];
  if (!path) return;
  if (ev.shiftKey && p.selectedPaths.length > 0) {
    const anchor = paths.indexOf(p.selectedPaths[p.selectedPaths.length - 1]);
    if (anchor >= 0) {
      const [lo, hi] = anchor < row ? [anchor, row] : [row, anchor];
      p.selectedPaths = paths.slice(lo, hi + 1);
    }
  } else if (ev.metaKey || ev.ctrlKey) {
    p.selectedPaths = p.selectedPaths.includes(path)
      ? p.selectedPaths.filter((item) => item !== path)
      : [...p.selectedPaths, path];
  } else {
    p.selectedPaths = [path];
  }
  renderPane(pane);
}

function renderHostCrumbs(pane: PaneId) {
  const p = state[pane];
  const root = el<HTMLElement>(`#pane-${pane}`);
  const crumbs = root.querySelector(".breadcrumbs")!;
  crumbs.innerHTML = "";
  if (!p.hostRoot || !p.hostPath) return;
  const rootBtn = document.createElement("button");
  rootBtn.type = "button";
  rootBtn.textContent = p.hostRoot.split("/").pop() || p.hostRoot;
  rootBtn.addEventListener("click", async () => {
    p.hostPath = p.hostRoot;
    p.selectedPaths = [];
    await refreshPane(pane);
  });
  crumbs.appendChild(rootBtn);
  if (p.hostPath === p.hostRoot) return;
  const rest = p.hostPath.slice(p.hostRoot.length).split("/").filter(Boolean);
  rest.forEach((seg, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = seg;
    b.addEventListener("click", async () => {
      p.hostPath = `${p.hostRoot}/${rest.slice(0, i + 1).join("/")}`;
      p.selectedPaths = [];
      await refreshPane(pane);
    });
    crumbs.appendChild(b);
  });
}

function describeTransfer(row: TransferRow): string {
  const skipped = row.notes.map((n) => `${n.path}: ${n.reason}`).join("; ");
  return skipped ? `Copied ${row.copied}. ${skipped}` : `Copied ${row.copied}.`;
}

function typeLabel(fileType: string): string {
  return fileType === "dir" ? "folder" : fileType;
}

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

const IMAGE_FILTERS = [
  {
    name: "Ensoniq disk",
    extensions: ["img", "iso", "hfe", "ede", "eda", "gkh", "dmg", "cdr", "efe", "efa"],
  },
];

async function openImageOnPane(pane: PaneId) {
  const path = await pickFile("Open Ensoniq source or disk image", false, IMAGE_FILTERS);
  if (!path) return;
  await openPathOnPane(pane, path);
}

async function openPathOnPane(pane: PaneId, path: string) {
  try {
    const summary = await api.openSource(path);
    const p = state[pane];
    p.cardDir = null;
    p.scsiId = null;
    p.sourcePath = path;
    p.hostPath = null;
    p.hostRoot = null;
    p.hostEntries = null;
    p.dirPath = [];
    p.selectedIndex = null;
    p.selectedIndexes = [];
    p.selectedPaths = [];
    if (summary.kind === "volume" && summary.volume_path) {
      p.imagePath = summary.volume_path;
      p.writePolicy = summary.write_policy;
    } else if (summary.kind === "volume") {
      p.imagePath = path;
      p.writePolicy = summary.write_policy;
    } else {
      setStatus(`${summary.kind} opened read-only at ${path}; pick a .img to list/copy.`, true);
      return;
    }
    await refreshPane(pane);
    const mode = p.writePolicy === "read_only_source" ? " (read-only)" : "";
    setStatus(`Opened on ${pane}: ${p.sourcePath ?? p.imagePath}${mode}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function openZuluCard(pane: PaneId) {
  const cardDir = await pickFile("Open ZuluSCSI card folder", true);
  if (!cardDir) return;
  try {
    await loadZuluCard(pane, cardDir);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function loadZuluCard(pane: PaneId, cardDir: string) {
  const images = await api.zuluList(cardDir);
    state[pane].cardDir = cardDir;
    state[pane].hostPath = null;
    state[pane].hostRoot = null;
    state[pane].hostEntries = null;
    state[pane].selectedPaths = [];
    const listEl = el<HTMLSelectElement>(`#zulu-pick-${pane}`);
    listEl.innerHTML = "";
    for (const img of images) {
      const opt = document.createElement("option");
      opt.value = img.path;
      opt.dataset.scsi = String(img.id);
      opt.textContent = `HD${img.id} (${img.kind}) ${img.volume_label ?? img.label_hint ?? ""}`.trim();
      listEl.appendChild(opt);
    }
    listEl.hidden = images.length === 0;
    if (images.length > 0) {
      state[pane].imagePath = images[0].path;
      state[pane].scsiId = images[0].id;
      state[pane].writePolicy = "writable_raw";
      state[pane].dirPath = [];
      await refreshPane(pane);
    }
    const problems = images.flatMap((img) => img.notes.map((note) => `HD${img.id}: ${note}`));
    setStatus(
      problems.length
        ? `Zulu card ${cardDir}. ${problems.join(" · ")}`
        : `Zulu card ${cardDir}: ${images.length} image(s). Device bytes match their SCSI ids.`,
      problems.length > 0,
    );
}

async function onZuluPickChange(pane: PaneId) {
  const sel = el<HTMLSelectElement>(`#zulu-pick-${pane}`);
  state[pane].imagePath = sel.value;
  const scsi = sel.selectedOptions[0]?.dataset.scsi;
  state[pane].scsiId = scsi === undefined ? null : Number(scsi);
  state[pane].dirPath = [];
  await refreshPane(pane);
}

async function openFolderOnPane(pane: PaneId) {
  const path = await pickFile("Open a folder of EFE and EFA files", true);
  if (!path) return;
  const p = state[pane];
  p.hostRoot = path;
  p.hostPath = path;
  p.imagePath = null;
  p.cardDir = null;
  p.listing = null;
  p.bootMeta = null;
  p.dirPath = [];
  p.selectedIndexes = [];
  p.selectedIndex = null;
  p.selectedPaths = [];
  p.writePolicy = null;
  await refreshPane(pane);
  setStatus(`Folder on ${pane}: ${path}`);
}

function requireWritableDisk(pane: PaneId): boolean {
  const p = state[pane];
  if (p.writePolicy && p.writePolicy !== "writable_raw") {
    setStatus("That disk is read-only.", true);
    return false;
  }
  if (!p.imagePath) {
    setStatus("Open a disk image on that side first.", true);
    return false;
  }
  return true;
}

function folderName(pane: PaneId): string {
  return el<HTMLInputElement>(`#folder-${pane}`).value.trim();
}

async function resetBanks(pane: PaneId) {
  if (!requireWritableDisk(pane)) return;
  const p = state[pane];
  const selectedDirs = (p.listing?.entries ?? []).filter(
    (entry) => p.selectedIndexes.includes(entry.index) && entry.file_type === "dir",
  );
  const dirPath =
    selectedDirs.length === 1 ? [...p.dirPath, selectedDirs[0].name] : p.dirPath;
  try {
    const report = await api.volResetBanks(p.imagePath!, dirPath, false);
    if (report.other_labels.length > 0) {
      const names = report.other_labels.join(", ");
      const ok = window.confirm(
        `Some banks name ${names} instead of this disk. Point those at this disk too?`,
      );
      if (!ok) {
        const skipped =
          report.skipped === 0 ? "" : ` Left ${report.skipped} that do not point at a file here.`;
        setStatus(
          report.patched === 0
            ? `Left banks named ${names}.${skipped}`
            : `Reset ${report.patched} bank track${report.patched === 1 ? "" : "s"} that already name this disk. Left banks named ${names}.${skipped}`,
        );
        return;
      }
    }
    const done =
      report.other_labels.length > 0
        ? await api.volResetBanks(p.imagePath!, dirPath, true)
        : report;
    const skipped =
      done.skipped === 0 ? "" : ` Left ${done.skipped} that do not point at a file here.`;
    setStatus(
      done.patched === 0
        ? `No bank in ${done.folder} pointed at a file on this disk.${skipped}`
        : `Reset ${done.patched} bank track${done.patched === 1 ? "" : "s"} inside ${done.folder} onto this disk.${skipped}`,
    );
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function setDiskIdentity(pane: PaneId) {
  if (!requireWritableDisk(pane)) return;
  const p = state[pane];
  try {
    const current = await api.volIdentity(p.imagePath!);
    const label = window.prompt("Disk label (7 characters, the part a bank stores)", current.label);
    if (label === null) return;
    const suggested = p.scsiId === null ? String(current.device_id) : String(p.scsiId + 1);
    const deviceText = window.prompt("Device byte (0 floppy, 1–8 = SCSI 0–7)", suggested);
    if (deviceText === null) return;
    const device = Number(deviceText);
    if (!Number.isInteger(device) || device < 0 || device > 8) {
      setStatus("Device byte is 0 for the floppy, or 1–8 for SCSI ids 0–7.", true);
      return;
    }
    const saved = await api.volSetIdentity(p.imagePath!, device, label);
    setStatus(`Disk label ${saved.label}, device ${saved.device_id}.`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function newFolder(pane: PaneId) {
  if (!requireWritableDisk(pane)) return;
  let name = folderName(pane);
  if (!name) {
    const typed = window.prompt("Folder name (12 characters)");
    if (typed === null) return;
    name = typed.trim();
    if (!name) {
      setStatus("Type a folder name.", true);
      return;
    }
    el<HTMLInputElement>(`#folder-${pane}`).value = name;
  }
  const p = state[pane];
  try {
    const created = await api.volMkdir(p.imagePath!, p.dirPath, name);
    await refreshPane(pane);
    setStatus(`Created folder ${created}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function moveIntoFolder(pane: PaneId) {
  if (!requireWritableDisk(pane)) return;
  const p = state[pane];
  if (p.selectedIndexes.length === 0) {
    setStatus("Select the files to move.", true);
    return;
  }
  let name = folderName(pane);
  if (!name) {
    const selectedDirs = (p.listing?.entries ?? []).filter(
      (entry) => p.selectedIndexes.includes(entry.index) && entry.file_type === "dir",
    );
    if (selectedDirs.length === 1 && p.selectedIndexes.length > 1) {
      name = selectedDirs[0].name;
    }
  }
  if (!name) {
    setStatus("Type a folder name, or select a folder together with the files to move into it.", true);
    return;
  }
  try {
    const result = await api.volMove(p.imagePath!, p.dirPath, p.selectedIndexes, name);
    p.selectedIndexes = [];
    p.selectedIndex = null;
    await refreshPane(pane);
    setStatus(`Moved ${result.moved} into ${result.folder}. Banks that pointed at those files now follow them.`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function removeFromPane(pane: PaneId) {
  const p = state[pane];
  if (p.writePolicy && p.writePolicy !== "writable_raw") {
    setStatus("That disk is read-only.", true);
    return;
  }
  if (!p.imagePath || p.selectedIndexes.length === 0) {
    setStatus("Select files or folders on a disk to remove.", true);
    return;
  }
  try {
    await api.volRemove(p.imagePath, p.dirPath, p.selectedIndexes);
    const count = p.selectedIndexes.length;
    p.selectedIndexes = [];
    p.selectedIndex = null;
    await refreshPane(pane);
    setStatus(`Removed ${count} from ${p.imagePath}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

function isBankType(fileType: string): boolean {
  return fileType === "bank" || fileType === "eps-16 bank" || fileType === "asr bank";
}

function renderBankMap(name: string, view: BankMapRow) {
  const panel = el<HTMLElement>("#bank-map");
  const rows = view.tracks
    .map((track) => {
      if (track.slots.length === 0) {
        return `<tr><td>${escapeHtml(track.label)}</td><td colspan="4">empty</td></tr>`;
      }
      const sameDisk = track.disk_name === view.this_disk;
      const sameDevice = track.device === view.this_device;
      const where = track.resolved ?? "not on this disk";
      const mark = sameDisk && sameDevice ? "" : " miss";
      return `<tr>
        <td>${escapeHtml(track.label)}</td>
        <td class="${mark.trim()}">${track.device}</td>
        <td class="${sameDisk ? "" : "miss"}">${escapeHtml(track.disk_name)}</td>
        <td>${track.slots.join(" → ")}</td>
        <td>${escapeHtml(where)}</td>
      </tr>`;
    })
    .join("");
  panel.hidden = false;
  panel.innerHTML = `
    <header>
      <strong>${escapeHtml(name)}</strong>
      <span>This disk is device ${view.this_device}, name ${escapeHtml(view.this_disk)}</span>
      <button type="button" id="bank-map-close">Close</button>
    </header>
    <table>
      <thead><tr><th>Slot</th><th>Device</th><th>Disk</th><th>Path</th><th>On this disk</th></tr></thead>
      <tbody>${rows}</tbody>
    </table>`;
  el("#bank-map-close").addEventListener("click", () => {
    panel.hidden = true;
    panel.innerHTML = "";
  });
}

async function showBankPaths(pane: PaneId) {
  const p = state[pane];
  if (!p.imagePath || p.selectedIndexes.length !== 1) {
    setStatus("Select one bank on a disk.", true);
    return;
  }
  const entry = p.listing?.entries.find((e) => e.index === p.selectedIndexes[0]);
  if (!entry || !isBankType(entry.file_type)) {
    setStatus("Select a bank, EPS-16 bank, or ASR bank.", true);
    return;
  }
  try {
    const view = await api.volBankMap(p.imagePath, p.dirPath, entry.index);
    renderBankMap(entry.name, view);
    setStatus(`Bank paths for ${entry.name}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function sortPane(pane: PaneId) {
  const p = state[pane];
  if (p.writePolicy && p.writePolicy !== "writable_raw") {
    setStatus("That disk is read-only.", true);
    return;
  }
  if (!p.imagePath) {
    setStatus("Sorting changes a disk. Open an image in this pane.", true);
    return;
  }
  try {
    await api.volSort(p.imagePath, p.dirPath);
    await refreshPane(pane);
    setStatus("Sorted by name. Banks on this disk follow the new slots. Root slot 5 stayed in place.");
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function copyLeftToRight() {
  const src = state.left;
  const dst = state.right;
  if (!dst.imagePath) {
    setStatus("Open a disk as the destination.", true);
    return;
  }
  if (dst.writePolicy && dst.writePolicy !== "writable_raw") {
    setStatus("The destination is read-only.", true);
    return;
  }
  const rewrite = el<HTMLInputElement>("#rewrite-banks").checked;
  try {
    if (src.hostPath) {
      if (src.selectedPaths.length === 0) {
        setStatus("Select one or more files or folders.", true);
        return;
      }
      const row = await api.volImport(
        dst.imagePath,
        dst.dirPath,
        src.selectedPaths,
        dst.dirPath.length,
      );
      setStatus(describeTransfer(row));
      await refreshPane("right");
      return;
    }
    if (!src.imagePath || src.selectedIndexes.length === 0) {
      setStatus("Select one or more files or folders.", true);
      return;
    }
    if (src.selectedIndexes.length === 1) {
      const only = src.listing?.entries.find((e) => e.index === src.selectedIndexes[0]);
      const override = el<HTMLInputElement>("#copy-name").value.trim();
      if (only && only.file_type !== "dir" && override) {
        const row = await api.volCp({
          src: src.imagePath,
          dst: dst.imagePath,
          srcIndex: only.index,
          name: override,
          rewriteBanks: rewrite,
          srcDirPath: src.dirPath,
          dstDirPath: dst.dirPath,
        });
        setStatus(`Copied to slot ${row.dst_index} as ${row.name}`);
        await refreshPane("right");
        return;
      }
    }
    const row = await api.volCopyMany({
      src: src.imagePath,
      dst: dst.imagePath,
      indexes: src.selectedIndexes,
      srcDirPath: src.dirPath,
      dstDirPath: dst.dirPath,
      folderDepth: dst.dirPath.length,
      rewriteBanks: rewrite,
    });
    setStatus(
      `${describeTransfer(row)} Banks that named the source disk now use this disk and the new slots.`,
    );
    await refreshPane("right");
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function setSlot5On(pane: PaneId) {
  const p = state[pane];
  if (!p.imagePath || p.selectedIndex === null || p.dirPath.length > 0) {
    setStatus("Select a root entry on an open volume.", true);
    return;
  }
  try {
    p.bootMeta = await api.setSlot5(p.imagePath, p.selectedIndex);
    await refreshPane(pane);
    setStatus(`Root #5 presentation: ${p.bootMeta.presentation_badge}. Banks on this disk follow the new slots.`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function previewCapacity() {
  const gib = Number(el<HTMLInputElement>("#size-gib").value) || 2;
  const sizeBytes = Math.floor(gib * 1024 * 1024 * 1024);
  const preview = await api.capacityPreview(sizeBytes);
  const box = el<HTMLElement>("#capacity-hint");
  box.textContent = preview.message;
  box.className = `capacity-hint ${capacityClassWarn(preview.capacity_class)}`;
}

function diskLabel(): string {
  const raw = el<HTMLInputElement>("#disk-name").value.trim();
  return (raw || "LIBRARY").slice(0, 12);
}

async function formatDest() {
  const label = diskLabel();
  const path = await pickNewImage(`${label}.img`);
  if (!path) return;
  const gib = Number(el<HTMLInputElement>("#size-gib").value) || 2;
  const sizeBytes = Math.floor(gib * 1024 * 1024 * 1024);
  const force = el<HTMLInputElement>("#force-large").checked;
  try {
    const row = await api.volFormat(path, sizeBytes, force, label);
    state.right.imagePath = row.path;
    state.right.writePolicy = "writable_raw";
    state.right.cardDir = null;
    state.right.dirPath = [];
    await refreshPane("right");
    setStatus(`Formatted ${row.path} as ${label} (${row.capacity_class})`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function installOsOnOpenDrive() {
  const pane: PaneId | null = state.right.imagePath
    ? "right"
    : state.left.imagePath
      ? "left"
      : null;
  if (!pane || !state[pane].imagePath) {
    setStatus("Open the drive that should receive the OS.", true);
    return;
  }
  if (state[pane].writePolicy && state[pane].writePolicy !== "writable_raw") {
    setStatus("That drive is read-only.", true);
    return;
  }
  const os = await pickFile("Choose an OS file", false, [
    { name: "Ensoniq OS", extensions: ["efa", "efe"] },
  ]);
  if (!os) return;
  try {
    await api.installOs(state[pane].imagePath!, os);
    state[pane].dirPath = [];
    await refreshPane(pane);
    setStatus(`Installed OS on ${state[pane].imagePath} as ASR-OS in slot 0`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function createHdOnCard() {
  const pane = state.left.cardDir ? "left" : state.right.cardDir ? "right" : null;
  if (!pane) {
    setStatus("Open a Zulu card, or use New Zulu card to make one.", true);
    return;
  }
  const cardDir = state[pane].cardDir!;
  const id = Number(el<HTMLInputElement>("#hd-id").value);
  const gib = Number(el<HTMLInputElement>("#size-gib").value) || 2;
  const sizeBytes = Math.floor(gib * 1024 * 1024 * 1024);
  const force = el<HTMLInputElement>("#force-large").checked;
  try {
    const row = await api.zuluCreateHd(cardDir, id, sizeBytes, force, diskLabel());
    await loadZuluCard(pane, cardDir);
    setStatus(`Created ${row.path} (${row.capacity_class})`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function createZuluCard() {
  const cardDir = await pickFile("Folder or drive for the new Zulu card", true);
  if (!cardDir) return;
  const id = Number(el<HTMLInputElement>("#hd-id").value);
  const gib = Number(el<HTMLInputElement>("#size-gib").value) || 2;
  const sizeBytes = Math.floor(gib * 1024 * 1024 * 1024);
  const force = el<HTMLInputElement>("#force-large").checked;
  setStatus(`Creating a Zulu card in ${cardDir}…`);
  try {
    const row = await api.zuluCreateCard(cardDir, id, sizeBytes, force, diskLabel());
    await loadZuluCard("right", row.path);
    setStatus(`Created Zulu card ${row.path} with ${row.image} (${row.capacity_class})`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

function wirePane(pane: PaneId) {
  el(`#open-file-${pane}`).addEventListener("click", () => openImageOnPane(pane));
  el(`#open-folder-${pane}`).addEventListener("click", () => openFolderOnPane(pane));
  el(`#sort-${pane}`).addEventListener("click", () => sortPane(pane));
  el(`#remove-${pane}`).addEventListener("click", () => removeFromPane(pane));
  el(`#bank-${pane}`).addEventListener("click", () => showBankPaths(pane));
  el(`#fix-labels-${pane}`).addEventListener("click", () => resetBanks(pane));
  el(`#identity-${pane}`).addEventListener("click", () => setDiskIdentity(pane));
  el(`#mkdir-${pane}`).addEventListener("click", () => newFolder(pane));
  el(`#move-${pane}`).addEventListener("click", () => moveIntoFolder(pane));
  el(`#open-card-${pane}`).addEventListener("click", () => openZuluCard(pane));
  el(`#zulu-pick-${pane}`).addEventListener("change", () => onZuluPickChange(pane));
  el(`#set-slot5-${pane}`).addEventListener("click", () => setSlot5On(pane));
}

window.addEventListener("DOMContentLoaded", () => {
  wirePane("left");
  wirePane("right");
  el("#copy-btn").addEventListener("click", () => copyLeftToRight());
  el("#format-btn").addEventListener("click", () => formatDest());
  el("#install-os-btn").addEventListener("click", () => installOsOnOpenDrive());
  el("#create-hd-btn").addEventListener("click", () => createHdOnCard());
  el("#create-card-btn").addEventListener("click", () => createZuluCard());
  el("#size-gib").addEventListener("input", () => previewCapacity());
  previewCapacity();
  renderPane("left");
  renderPane("right");
});