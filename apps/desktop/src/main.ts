import { defaultRemapRootIndex, guessRootFolder, remapRootChoices } from "./labelRoot";
import { volumeTrail } from "./navigation";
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
type SlotMove = { from: number[]; to: number[] };
type VolFacts = {
  label: string;
  device_id: number;
  size_bytes: number;
  free_bytes: number;
  os_present: boolean;
  disk_os_version: [number, number] | null;
  rom_os_version: [number, number] | null;
};
type ZuluChoice = { id: number; path: string; text: string };

type PaneState = {
  label: string;
  imagePath: string | null;
  sourcePath: string | null;
  cardDir: string | null;
  dirPath: string[];
  listing: VolLsJson | null;
  bootMeta: BootMetaRow | null;
  facts: VolFacts | null;
  selectedIndex: number | null;
  selectedIndexes: number[];
  hostRoot: string | null;
  hostPath: string | null;
  hostReturn: { root: string; path: string } | null;
  hostEntries: HostRow[] | null;
  selectedPaths: string[];
  writePolicy: string | null;
  scsiId: number | null;
  zuluImages: ZuluChoice[];
  pending: SlotMove[];
  pendingHold: boolean;
  pendingTimer: number | null;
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
    facts: null,
    selectedIndex: null,
    selectedIndexes: [],
    hostRoot: null,
    hostPath: null,
    hostReturn: null,
    hostEntries: null,
    selectedPaths: [],
    writePolicy: null,
    scsiId: null,
    zuluImages: [],
    pending: [],
    pendingHold: false,
    pendingTimer: null,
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
  el("#status-text").textContent = msg;
  bar.classList.toggle("error", isError);
  bar.classList.remove("busy");
}

function setBusy(msg: string) {
  document.body.classList.add("busy");
  const bar = el<HTMLElement>("#status-bar");
  el("#status-text").textContent = msg;
  bar.classList.remove("error");
  bar.classList.add("busy");
}

function clearBusy() {
  document.body.classList.remove("busy");
  el<HTMLElement>("#status-bar").classList.remove("busy");
}

function showAbout() {
  const dialog = el<HTMLDialogElement>("#sheet");
  el("#sheet-title").textContent = "About Ensoniq File Manager";
  const box = el("#sheet-fields");
  box.innerHTML = "";
  const body = document.createElement("div");
  body.className = "about-body";
  body.innerHTML = `
    <p>Ensoniq File Manager manages ZuluSCSI cards and Ensoniq ASR disk images. It is original software, licensed under MIT or Apache-2.0.</p>
    <p>Thanks to the people who documented and explored these formats over the years — among them Thoralt Franz, Gary Giebler, Steve Quartly, Terje Finstad, Juha Forsten, and others in the Ensoniq community — and to the makers of tools such as EnsoniqFS, EpsLin, and Translator that helped keep the instruments usable.</p>
    <p>Ensoniq, ASR, and related names are trademarks of their owners.</p>
    <p>The core browser and copy tools stay open. Later paid options may include a bank editor or WAV extraction; binary builds may invite donations without locking the source tree.</p>
  `;
  box.appendChild(body);
  el("#sheet-hint").textContent = "";
  const ok = el<HTMLButtonElement>("#sheet-ok");
  const cancel = el<HTMLButtonElement>("#sheet-cancel");
  ok.hidden = true;
  cancel.textContent = "Close";
  const form = el<HTMLFormElement>("#sheet-form");
  const restore = () => {
    ok.hidden = false;
    cancel.textContent = "Cancel";
    cancel.onclick = null;
  };
  const onClose = () => {
    dialog.removeEventListener("close", onClose);
    form.removeEventListener("submit", onSubmit);
    restore();
  };
  const onSubmit = (ev: Event) => {
    ev.preventDefault();
    dialog.close();
  };
  form.addEventListener("submit", onSubmit);
  dialog.addEventListener("close", onClose);
  cancel.onclick = () => dialog.close();
  dialog.showModal();
}

async function refreshPane(pane: PaneId) {
  const p = state[pane];
  // The backend refuses every write to the left disk, whatever the UI does.
  if (pane === "left") await api.volSetSource(p.imagePath).catch(() => {});
  if (p.hostPath) {
    try {
      p.hostEntries = await api.hostLs(p.hostPath);
      p.listing = null;
      p.bootMeta = null;
      p.facts = null;
      renderPane(pane);
    } catch (e) {
      setStatus(`${pane}: ${e}`, true);
    }
    return;
  }
  if (!p.imagePath) {
    p.hostEntries = null;
    p.facts = null;
    renderPane(pane);
    return;
  }
  try {
    p.listing = await api.volLs(p.imagePath, p.dirPath);
    p.bootMeta = p.dirPath.length === 0 ? await api.bootMeta(p.imagePath) : null;
    p.facts = await api.volFacts(p.imagePath);
    renderPane(pane);
  } catch (e) {
    setStatus(`${pane}: ${e}`, true);
  }
}

function otherPane(pane: PaneId): PaneId {
  return pane === "left" ? "right" : "left";
}

function formatBytes(bytes: number): string {
  const gib = bytes / (1024 * 1024 * 1024);
  if (gib >= 0.1) return `${gib.toFixed(1)} GiB`;
  return `${Math.max(1, Math.round(bytes / (1024 * 1024)))} MiB`;
}

function osFact(facts: VolFacts): string {
  if (facts.disk_os_version) {
    const [major, minor] = facts.disk_os_version;
    const rom = facts.rom_os_version
      ? ` · ROM ${facts.rom_os_version[0]}.${facts.rom_os_version[1]}`
      : "";
    return `OS ${major}.${minor}${rom}`;
  }
  return facts.os_present ? "OS installed" : "No OS";
}

function renderDiskHead(pane: PaneId) {
  const p = state[pane];
  const name = el<HTMLButtonElement>(`#volume-${pane}`);
  const facts = el<HTMLElement>(`#facts-${pane}`);
  const pending = el<HTMLButtonElement>(`#pending-${pane}`);
  if (p.facts) {
    const scsi = p.scsiId === null ? "" : ` · HD${p.scsiId}`;
    name.textContent = `${p.facts.label}${scsi} · device ${p.facts.device_id}`;
    facts.textContent = `${formatBytes(p.facts.free_bytes)} free of ${formatBytes(p.facts.size_bytes)} · ${osFact(p.facts)}`;
  } else if (p.hostPath) {
    name.textContent = p.hostPath.split("/").pop() || p.hostPath;
    facts.textContent = "Folder on this Mac";
  } else {
    name.textContent = p.label;
    facts.textContent = "";
  }
  pending.hidden = p.pending.length === 0;
  const root = el<HTMLElement>(`#pane-${pane}`);
  const empty = root.querySelector<HTMLElement>(".empty-state")!;
  const table = root.querySelector("table")!;
  const showEmpty = !p.imagePath && !p.hostPath;
  empty.hidden = !showEmpty;
  table.hidden = showEmpty;
  if (showEmpty) {
    empty.innerHTML = "";
    for (const [label, run] of [
      ["Open image…", () => openImageOnPane(pane)],
      ["Open folder…", () => openFolderOnPane(pane)],
      ["Open Zulu card…", () => openZuluCard(pane)],
    ] as const) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = label;
      button.addEventListener("click", () => run());
      empty.appendChild(button);
    }
  }
  renderCommands(pane);
}

function renderCommands(pane: PaneId) {
  const bar = el<HTMLElement>(`#commands-${pane}`);
  bar.innerHTML = "";
  const commands = commandsFor(pane);
  if (commands.length === 0) {
    const hint = document.createElement("span");
    hint.className = "command-hint";
    hint.textContent = "Select a file";
    bar.appendChild(hint);
    return;
  }
  for (const command of commands) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = command.label;
    button.addEventListener("click", () => command.run());
    bar.appendChild(button);
  }
}

function commandsFor(pane: PaneId): { label: string; run: () => void }[] {
  const p = state[pane];
  const cmds: { label: string; run: () => void }[] = [];
  const selected = p.listing?.entries.filter((e) => p.selectedIndexes.includes(e.index)) ?? [];
  if (selected.length > 0 || p.selectedPaths.length > 0) {
    const dest = state[otherPane(pane)];
    const destName = dest.facts?.label ?? dest.label;
    cmds.push({ label: `Copy to ${destName}`, run: () => copySelection(pane, false) });
    if (selected.length === 1 && isBankType(selected[0].file_type)) {
      cmds.push({ label: "Bank paths", run: () => showBankPaths(pane) });
    }
    if (selected.length === 1 && selected[0].file_type === "dir") {
      cmds.push({ label: "Reset banks", run: () => resetBanks(pane) });
    }
    if (selected.some((entry) => entry.file_type === "dir") && selected.length > 1) {
      cmds.push({ label: "Move into folder", run: () => moveIntoFolder(pane) });
    }
    cmds.push({ label: "Remove", run: () => removeFromPane(pane) });
  }
  return cmds;
}

function renderPane(pane: PaneId) {
  const p = state[pane];
  const root = el<HTMLElement>(`#pane-${pane}`);
  const listing = root.querySelector<HTMLElement>(".listing")!;
  const scrollTop = listing.scrollTop;
  const tbody = root.querySelector("tbody")!;
  const restoreScroll = () => {
    listing.scrollTop = scrollTop;
  };
  renderDiskHead(pane);
  const switchBtn = el<HTMLButtonElement>(`#show-${pane}`);
  if (p.facts) switchBtn.textContent = p.facts.label;
  else if (p.hostPath) switchBtn.textContent = p.hostPath.split("/").pop() || p.label;
  else switchBtn.textContent = p.label;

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
      tr.draggable = true;
      bindPressMenu(tr, (x, y) => {
        if (!p.selectedPaths.includes(entry.path)) {
          p.selectedPaths = [entry.path];
          renderPane(pane);
        }
        openMenu(pane, x, y, commandsFor(pane));
      });
      tr.addEventListener("dragstart", (ev) => {
        ev.dataTransfer?.setData(
          "application/x-ensiq",
          JSON.stringify({ pane, paths: p.selectedPaths.includes(entry.path) ? p.selectedPaths : [entry.path] }),
        );
      });
      tr.addEventListener("click", (ev) => selectHost(pane, row, ev));
      tr.addEventListener("dblclick", async () => {
        if (entry.is_dir) {
          p.hostPath = entry.path;
          p.selectedPaths = [];
          await refreshPane(pane);
          return;
        }
        if (entry.file_type === "image") {
          const from =
            p.hostRoot && p.hostPath ? { root: p.hostRoot, path: p.hostPath } : null;
          await openPathOnPane(pane, entry.path, from);
        }
      });
      tbody.appendChild(tr);
    });
    renderHostCrumbs(pane);
    restoreScroll();
    return;
  }
  if (!p.listing) {
    restoreScroll();
    return;
  }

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
    const fixedOs = entry.file_type === "os" && entry.index === 0 && p.dirPath.length === 0;
    tr.draggable = !fixedOs;
    tr.addEventListener("dragstart", (ev) => {
      if (fixedOs) {
        ev.preventDefault();
        return;
      }
      const indexes = p.selectedIndexes.includes(entry.index) ? p.selectedIndexes : [entry.index];
      ev.dataTransfer?.setData(
        "application/x-ensiq",
        JSON.stringify({ pane, dirPath: p.dirPath, indexes, image: p.imagePath }),
      );
      if (ev.dataTransfer) ev.dataTransfer.effectAllowed = "copyMove";
    });
    tr.addEventListener("dragover", (ev) => {
      ev.preventDefault();
      if (ev.dataTransfer) ev.dataTransfer.dropEffect = ev.altKey ? "move" : "copy";
    });
    tr.addEventListener("drop", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      void onDropRow(pane, entry.index, entry.file_type, entry.name, ev);
    });
    bindPressMenu(tr, (x, y) => {
      if (!p.selectedIndexes.includes(entry.index)) {
        p.selectedIndexes = [entry.index];
        p.selectedIndex = entry.index;
        renderPane(pane);
      }
      openMenu(pane, x, y, commandsFor(pane));
    });
    tr.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      if (!p.selectedIndexes.includes(entry.index)) {
        p.selectedIndexes = [entry.index];
        p.selectedIndex = entry.index;
        renderPane(pane);
      }
      openMenu(pane, ev.clientX, ev.clientY, commandsFor(pane));
    });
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

  const folderLabel = p.hostReturn
    ? p.hostReturn.path.split("/").filter(Boolean).pop() || "Folder"
    : null;
  const crumbs = root.querySelector(".breadcrumbs")!;
  crumbs.innerHTML = "";
  for (const crumb of volumeTrail(folderLabel, p.dirPath)) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = crumb.target === "folder" ? `← ${crumb.label}` : crumb.label;
    b.addEventListener("click", async () => {
      if (crumb.target === "folder") {
        await returnToFolder(pane);
        return;
      }
      p.dirPath = crumb.target === "root" ? [] : p.dirPath.slice(0, crumb.target);
      await refreshPane(pane);
    });
    crumbs.appendChild(b);
  }
  restoreScroll();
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

async function openPathOnPane(
  pane: PaneId,
  path: string,
  fromHost: { root: string; path: string } | null = null,
) {
  await leaveDisk(pane);
  try {
    const summary = await api.openSource(path);
    const p = state[pane];
    p.cardDir = null;
    p.zuluImages = [];
    p.scsiId = null;
    p.sourcePath = path;
    p.hostPath = null;
    p.hostRoot = null;
    p.hostEntries = null;
    p.hostReturn = fromHost;
    p.dirPath = [];
    p.selectedIndex = null;
    p.selectedIndexes = [];
    p.selectedPaths = [];
    if (summary.kind === "volume" && summary.volume_path) {
      p.imagePath = summary.volume_path;
      p.writePolicy = pane === "left" ? "read_only_source" : summary.write_policy;
    } else if (summary.kind === "volume") {
      p.imagePath = path;
      p.writePolicy = pane === "left" ? "read_only_source" : summary.write_policy;
    } else {
      if (fromHost) await returnToFolder(pane);
      setStatus(`${summary.kind} opened read-only at ${path}; pick a .img to list/copy.`, true);
      return;
    }
    await refreshPane(pane);
    const mode = p.writePolicy === "read_only_source" ? " (read-only)" : "";
    setStatus(`Opened on ${pane}: ${p.sourcePath ?? p.imagePath}${mode}`);
    if (p.imagePath) await offerLayoutRepair(pane, p.imagePath);
  } catch (e) {
    if (fromHost) {
      const p = state[pane];
      p.hostReturn = fromHost;
      await returnToFolder(pane);
    }
    setStatus(String(e), true);
  }
}

async function returnToFolder(pane: PaneId) {
  const back = state[pane].hostReturn;
  if (!back) return;
  await leaveDisk(pane);
  const p = state[pane];
  p.imagePath = null;
  p.sourcePath = null;
  p.cardDir = null;
  p.scsiId = null;
  p.zuluImages = [];
  p.writePolicy = null;
  p.facts = null;
  p.listing = null;
  p.bootMeta = null;
  p.dirPath = [];
  p.selectedIndex = null;
  p.selectedIndexes = [];
  p.selectedPaths = [];
  p.hostEntries = null;
  p.hostReturn = null;
  p.hostRoot = back.root;
  p.hostPath = back.path;
  await refreshPane(pane);
  setStatus(`Back in ${back.path}`);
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
  const p = state[pane];
  p.cardDir = cardDir;
  p.hostPath = null;
  p.hostRoot = null;
  p.hostReturn = null;
  p.hostEntries = null;
  p.selectedPaths = [];
  p.zuluImages = images.map((img) => ({
    id: img.id,
    path: img.path,
    text: `HD${img.id} ${img.volume_label ?? img.label_hint ?? img.kind}`.trim(),
  }));
  if (images.length > 0) {
    p.imagePath = images[0].path;
    p.scsiId = images[0].id;
    p.writePolicy = pane === "left" ? "read_only_source" : "writable_raw";
    p.dirPath = [];
    await refreshPane(pane);
    if (p.imagePath) await offerLayoutRepair(pane, p.imagePath);
  }
    const problems = images.flatMap((img) => img.notes.map((note) => `HD${img.id}: ${note}`));
    setStatus(
      problems.length
        ? `Zulu card ${cardDir}. ${problems.join(" · ")}`
        : `Zulu card ${cardDir}: ${images.length} image(s). Device bytes match their SCSI ids.`,
      problems.length > 0,
    );
}

async function onZuluPickChange(pane: PaneId, path: string, id: number) {
  await leaveDisk(pane);
  state[pane].imagePath = path;
  state[pane].scsiId = id;
  state[pane].dirPath = [];
  state[pane].selectedIndexes = [];
  await refreshPane(pane);
  if (state[pane].imagePath) await offerLayoutRepair(pane, state[pane].imagePath);
}

async function openFolderOnPane(pane: PaneId) {
  const path = await pickFile("Open a folder of EFE and EFA files", true);
  if (!path) return;
  await leaveDisk(pane);
  const p = state[pane];
  p.hostRoot = path;
  p.hostPath = path;
  p.hostReturn = null;
  p.imagePath = null;
  p.cardDir = null;
  p.zuluImages = [];
  p.facts = null;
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
  if (pane === "left") {
    setStatus("The source disk is read-only. Change the destination.", true);
    return false;
  }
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

function folderName(_pane: PaneId): string {
  return "";
}

type RemapSetup = {
  remapRoot: string[];
  labelRoots: { label: string; path: string[] }[];
};

/**
 * Pick the folder bank paths are relative to (may be above the folder we scan), then for
 * each foreign disk label pick the folder that stands in for that disk — or leave it alone.
 * Returns null when the user cancels.
 */
async function chooseRemapSetup(
  image: string,
  dirPath: string[],
): Promise<RemapSetup | null> {
  const folders = await api.volFolderPaths(image);
  const choices = remapRootChoices(dirPath, folders);
  const remapOptions = choices.map((choice, index) => ({
    value: String(index),
    label: choice.label,
  }));
  const labels = await api.volBankLabels(image, dirPath);
  const labelOptions = [
    { value: "", label: "Leave these banks as they are" },
    ...choices.map((choice, index) => ({ value: String(index), label: choice.label })),
  ];
  const fields = [
    {
      name: "remap_root",
      label:
        "Paths are relative to this folder. Use This disk (root) when banks already path from the volume root, or a parent when they still name a higher folder.",
      value: String(defaultRemapRootIndex(dirPath, choices)),
      options: remapOptions,
    },
    ...labels.map((entry) => {
      const folderChoices = choices.filter((c) => c.path.length > 0);
      const guess = guessRootFolder(
        entry.label,
        folderChoices.map((c) => c.path),
      );
      const guessed = guess >= 0 ? folderChoices[guess] : null;
      const guessChoice =
        guessed == null
          ? 0 // This disk (root) — mislabelled banks usually still resolve from the volume root
          : choices.findIndex(
              (c) =>
                c.path.length === guessed.path.length &&
                c.path.every((part, i) => part === guessed.path[i]),
            );
      return {
        name: entry.label,
        label: `${entry.label}: ${entry.tracks} track${entry.tracks === 1 ? "" : "s"} name another disk. Map that label onto:`,
        value: String(guessChoice >= 0 ? guessChoice : 0),
        options: labelOptions,
      };
    }),
  ];
  const answer = await askSheet("Remap bank paths", fields, "Reset banks");
  if (!answer) return null;
  const remapRoot = choices[Number(answer.remap_root)]?.path ?? dirPath;
  const labelRoots = labels
    .filter((entry) => answer[entry.label] !== "")
    .map((entry) => ({
      label: entry.label,
      path: choices[Number(answer[entry.label])]?.path ?? [],
    }));
  return { remapRoot, labelRoots };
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
    const setup = await chooseRemapSetup(p.imagePath!, dirPath);
    if (setup === null) return;
    const report = await api.volResetBanks(
      p.imagePath!,
      dirPath,
      false,
      setup.labelRoots,
      setup.remapRoot,
    );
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
        ? await api.volResetBanks(
            p.imagePath!,
            dirPath,
            true,
            setup.labelRoots,
            setup.remapRoot,
          )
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
    const suggested = p.scsiId === null ? String(current.device_id) : String(p.scsiId + 1);
    const answer = await askSheet(
      "Disk label",
      [
        { name: "label", label: "Label (7 characters, the part a bank stores)", value: current.label },
        { name: "device", label: "Device byte (0 floppy, 1–8 = SCSI 0–7)", value: suggested },
      ],
      "Set label",
    );
    if (!answer) return;
    const label = answer.label;
    const device = Number(answer.device);
    if (!Number.isInteger(device) || device < 0 || device > 8) {
      setStatus("Device byte is 0 for the floppy, or 1–8 for SCSI ids 0–7.", true);
      return;
    }
    const saved = await api.volSetIdentity(p.imagePath!, device, label);
    await refreshPane(pane);
    const banks =
      saved.banks === 0
        ? "No bank track used the previous disk name."
        : `Updated ${saved.banks} bank track${saved.banks === 1 ? "" : "s"} that used the previous name.`;
    setStatus(`Disk label ${saved.label}, device ${saved.device_id}. ${banks}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function newFolder(pane: PaneId) {
  if (!requireWritableDisk(pane)) return;
  const answer = await askSheet("New folder", [{ name: "name", label: "Folder name (12 characters)" }], "Create");
  const name = answer?.name.trim() ?? "";
  if (!name) {
    if (answer) setStatus("Type a folder name.", true);
    return;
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

async function copySelection(from: PaneId, move = false) {
  const src = state[from];
  const destId = otherPane(from);
  const dst = state[destId];
  if (!dst.imagePath) {
    setStatus("Open a disk on the other side.", true);
    return;
  }
  if (dst.writePolicy && dst.writePolicy !== "writable_raw") {
    setStatus("The other disk is read-only.", true);
    return;
  }
  try {
    if (src.hostPath) {
      if (src.selectedPaths.length === 0) {
        setStatus("Select one or more files or folders.", true);
        return;
      }
      const n = src.selectedPaths.length;
      setBusy(`Copying ${n} item${n === 1 ? "" : "s"} onto the destination…`);
      const row = await api.volImport(dst.imagePath, dst.dirPath, src.selectedPaths, dst.dirPath.length);
      clearBusy();
      setStatus(describeTransfer(row));
      await refreshPane(destId);
      return;
    }
    if (!src.imagePath || src.selectedIndexes.length === 0) {
      setStatus("Select one or more files or folders.", true);
      return;
    }
    if (move && src.imagePath === dst.imagePath) {
      setStatus("Hold Option and drop on a folder to move files inside this disk.", true);
      return;
    }
    const n = src.selectedIndexes.length;
    const verb = move ? "Moving" : "Copying";
    setBusy(`${verb} ${n} item${n === 1 ? "" : "s"} — the window stays usable while this runs…`);
    const row = await api.volCopyMany({
      src: src.imagePath,
      dst: dst.imagePath,
      indexes: src.selectedIndexes,
      srcDirPath: src.dirPath,
      dstDirPath: dst.dirPath,
      folderDepth: dst.dirPath.length,
      rewriteBanks: true,
    });
    if (move && from !== "left") await api.volRemove(src.imagePath, src.dirPath, src.selectedIndexes);
    clearBusy();
    setStatus(`${describeTransfer(row)} Banks that named the source disk now use this disk and the new slots.`);
    await refreshPane(destId);
    if (move && from !== "left") await refreshPane(from);
  } catch (e) {
    clearBusy();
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

async function diskSetup(
  title: string,
  askId = true,
): Promise<{ label: string; gib: number; force: boolean; id: number } | null> {
  const fields: SheetField[] = [
    { name: "label", label: "Disk name", value: "LIBRARY" },
    { name: "gib", label: "Size (GiB)", value: "2", type: "number" },
  ];
  if (askId) fields.push({ name: "id", label: "HD id (0–7, not 3)", value: "0", type: "number" });
  const answer = await askSheet(title, fields, "Continue");
  if (!answer) return null;
  const gib = Number(answer.gib) || 2;
  if (gib > 8) {
    const forced = await askSheet("This image is above 8 GiB. Format it anyway?", [], "Force");
    if (!forced) return null;
  }
  return {
    label: (answer.label.trim() || "LIBRARY").slice(0, 12),
    gib,
    force: gib > 8,
    id: Number(answer.id),
  };
}

async function formatImage(pane: PaneId) {
  const setup = await diskSetup("Format a new image", false);
  if (!setup) return;
  const path = await pickNewImage(`${setup.label}.img`);
  if (!path) return;
  const sizeBytes = Math.floor(setup.gib * 1024 * 1024 * 1024);
  try {
    const row = await api.volFormat(path, sizeBytes, setup.force, setup.label);
    state[pane].imagePath = row.path;
    state[pane].writePolicy = pane === "left" ? "read_only_source" : "writable_raw";
    state[pane].cardDir = null;
    state[pane].dirPath = [];
    state[pane].zuluImages = [];
    await refreshPane(pane);
    setStatus(`Formatted ${row.path} as ${setup.label} (${row.capacity_class}). ${extentNote(row.contiguous)}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function installOsOnPane(pane: PaneId) {
  if (!state[pane].imagePath) {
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

async function createHdOnCard(pane: PaneId) {
  if (!state[pane].cardDir) {
    setStatus("Open a Zulu card on this side first.", true);
    return;
  }
  const setup = await diskSetup("Create an HD on this card");
  if (!setup) return;
  const sizeBytes = Math.floor(setup.gib * 1024 * 1024 * 1024);
  try {
    const row = await api.zuluCreateHd(state[pane].cardDir!, setup.id, sizeBytes, setup.force, setup.label);
    await loadZuluCard(pane, state[pane].cardDir!);
    setStatus(`Created ${row.path} (${row.capacity_class}). ${extentNote(row.contiguous)}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function placeImageOnCard(pane: PaneId) {
  const cardDir = state[pane].cardDir ?? (await pickFile("Zulu card that should receive the image", true));
  if (!cardDir) return;
  const image = await pickFile("ASR disk image to put on the card", false, [
    { name: "ASR disk image", extensions: ["img", "iso", "ede"] },
  ]);
  if (!image) return;
  const answer = await askSheet(
    "Put the image on the card",
    [
      { name: "label", label: "Disk name", value: "LIBRARY" },
      { name: "id", label: "HD id (0–7, not 3)", value: "0", type: "number" },
    ],
    "Continue",
  );
  if (!answer) return;
  const id = Number(answer.id);
  const label = (answer.label.trim() || "LIBRARY").slice(0, 12);
  if (!Number.isInteger(id) || id < 0 || id > 7) {
    setStatus("HD id is 0–7. SCSI id 3 is the sampler, so the card refuses it.", true);
    return;
  }
  setStatus(`Putting ${image} on ${cardDir} as HD${id}…`);
  try {
    const row = await api.zuluPlaceHd(cardDir, image, id, label);
    await loadZuluCard(pane, cardDir);
    const layout = extentNote(row.contiguous);
    const banks =
      row.banks === 0
        ? "No bank track used the previous disk name."
        : `Updated ${row.banks} bank track${row.banks === 1 ? "" : "s"} that used the previous name.`;
    const fixed = row.repaired
      ? "The copy was not readable by the ASR, so its allocation table and folder pointers were repaired on the card (the source was not touched). "
      : "";
    setStatus(
      `HD${row.scsi_id} is ${row.label}, device ${row.device_id}. ${fixed}${banks} ${layout} Wrote the ASR settings into zuluscsi.ini.`,
    );
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function createZuluCard(pane: PaneId) {
  const cardDir = await pickFile("Folder or drive for the new Zulu card", true);
  if (!cardDir) return;
  const setup = await diskSetup("New Zulu card");
  if (!setup) return;
  const sizeBytes = Math.floor(setup.gib * 1024 * 1024 * 1024);
  setStatus(`Creating a Zulu card in ${cardDir}…`);
  try {
    const row = await api.zuluCreateCard(cardDir, setup.id, sizeBytes, setup.force, setup.label);
    await loadZuluCard(pane, row.path);
    setStatus(`Created Zulu card ${row.path} with ${row.image} (${row.capacity_class}). ${extentNote(row.contiguous)}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

type SheetField = {
  name: string;
  label: string;
  value?: string;
  type?: string;
  /** Renders a drop-down instead of a text box. */
  options?: { value: string; label: string }[];
};

function extentNote(contiguous: boolean): string {
  return contiguous
    ? "The image is one contiguous extent."
    : "The card file system would not give the image one contiguous extent, so reads may be slower.";
}

async function offerLayoutRepair(pane: PaneId, image: string) {
  try {
    const health = await api.volLayoutHealth(image);
    if (health.readable) return;
    if (pane === "left") {
      setStatus(
        "This disk is not readable by the ASR. Open it on the destination to repair it. The source is not changed.",
        true,
      );
      return;
    }
    const answer = await askSheet(
      "This disk is not readable by the ASR. Repair its allocation table and folder pointers here?",
      [],
      "Repair",
    );
    if (!answer) return;
    await repairDisk(pane);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function repairDisk(pane: PaneId) {
  const image = state[pane].imagePath;
  if (!image || !requireWritableDisk(pane)) return;
  try {
    const row = await api.volRepairLayout(image);
    await refreshPane(pane);
    const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
    const done = [
      row.directories > 0 ? `cleaned ${plural(row.directories, "folder")}` : "",
      row.relocated > 0 ? `moved ${plural(row.relocated, "file")} out of the allocation table` : "",
      row.parents > 0 ? `fixed ${plural(row.parents, "folder pointer")}` : "",
      row.junk_slots > 0 ? `cleared ${plural(row.junk_slots, "filler slot")}` : "",
    ].filter(Boolean);
    const health = await api.volLayoutHealth(image);
    const verdict = health.readable
      ? "The disk now passes the ASR layout check."
      : "The disk still fails the layout check; do not use it yet.";
    setStatus(`Repaired the disk: ${done.length ? done.join(", ") : "nothing needed changing"}. ${verdict}`, !health.readable);
  } catch (e) {
    setStatus(String(e), true);
  }
}

function askSheet(
  title: string,
  fields: SheetField[],
  ok = "OK",
  cancel = "Cancel",
): Promise<Record<string, string> | null> {
  const dialog = el<HTMLDialogElement>("#sheet");
  el("#sheet-title").textContent = title;
  const box = el("#sheet-fields");
  box.innerHTML = "";
  for (const field of fields) {
    const label = document.createElement("label");
    label.textContent = field.label;
    if (field.options) {
      const select = document.createElement("select");
      select.name = field.name;
      for (const option of field.options) {
        const node = document.createElement("option");
        node.value = option.value;
        node.textContent = option.label;
        select.appendChild(node);
      }
      select.value = field.value ?? field.options[0]?.value ?? "";
      label.appendChild(select);
    } else {
      const input = document.createElement("input");
      input.name = field.name;
      input.type = field.type ?? "text";
      input.value = field.value ?? "";
      label.appendChild(input);
    }
    box.appendChild(label);
  }
  el("#sheet-hint").textContent = "";
  const okBtn = el<HTMLButtonElement>("#sheet-ok");
  okBtn.hidden = false;
  okBtn.textContent = ok;
  el("#sheet-cancel").textContent = cancel;
  return new Promise((resolve) => {
    const form = el<HTMLFormElement>("#sheet-form");
    let settled = false;
    const finish = (value: Record<string, string> | null) => {
      if (settled) return;
      settled = true;
      form.removeEventListener("submit", onSubmit);
      dialog.removeEventListener("close", onClose);
      if (dialog.open) dialog.close();
      resolve(value);
    };
    const onSubmit = (ev: Event) => {
      ev.preventDefault();
      const data = new FormData(form);
      const record: Record<string, string> = {};
      for (const field of fields) record[field.name] = String(data.get(field.name) ?? "");
      finish(record);
    };
    const onClose = () => finish(null);
    form.addEventListener("submit", onSubmit);
    dialog.addEventListener("close", onClose);
    el("#sheet-cancel").onclick = () => dialog.close();
    dialog.showModal();
  });
}

function bindPressMenu(node: HTMLElement, open: (x: number, y: number) => void) {
  let timer: number | null = null;
  let x = 0;
  let y = 0;
  const cancel = () => {
    if (timer !== null) window.clearTimeout(timer);
    timer = null;
  };
  node.addEventListener("pointerdown", (ev) => {
    if (ev.pointerType === "mouse" && ev.button !== 0) return;
    x = ev.clientX;
    y = ev.clientY;
    timer = window.setTimeout(() => {
      timer = null;
      open(x, y);
    }, 500);
  });
  node.addEventListener("pointerup", cancel);
  node.addEventListener("pointerleave", cancel);
  node.addEventListener("pointermove", (ev) => {
    if (Math.hypot(ev.clientX - x, ev.clientY - y) > 8) cancel();
  });
}

function hideMenu() {
  el("#menu").hidden = true;
}

function openMenu(_pane: PaneId, x: number, y: number, commands: { label: string; run: () => void | Promise<void> }[]) {
  const menu = el<HTMLElement>("#menu");
  menu.innerHTML = "";
  for (const command of commands) {
    const button = document.createElement("button");
    button.type = "button";
    button.role = "menuitem";
    button.textContent = command.label;
    button.addEventListener("click", (ev) => {
      ev.stopPropagation();
      hideMenu();
      void command.run();
    });
    menu.appendChild(button);
  }
  menu.hidden = commands.length === 0;
  menu.style.left = `${Math.min(x, window.innerWidth - 240)}px`;
  menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - 48))}px`;
}

function volumeCommands(pane: PaneId): { label: string; run: () => void | Promise<void> }[] {
  const p = state[pane];
  const cmds: { label: string; run: () => void | Promise<void> }[] = [
    { label: "Open image…", run: () => openImageOnPane(pane) },
    { label: "Open folder…", run: () => openFolderOnPane(pane) },
    { label: "Open Zulu card…", run: () => openZuluCard(pane) },
    { label: "Format new image…", run: () => formatImage(pane) },
    { label: "New Zulu card…", run: () => createZuluCard(pane) },
  ];
  for (const image of p.zuluImages) {
    cmds.push({
      label: image.text,
      run: () => onZuluPickChange(pane, image.path, image.id),
    });
  }
  if (p.imagePath && pane === "right") {
    cmds.push(
      { label: "Set label", run: () => setDiskIdentity(pane) },
      { label: "Sort by name", run: () => sortPane(pane) },
      { label: "New folder", run: () => newFolder(pane) },
      { label: "Install OS…", run: () => installOsOnPane(pane) },
      { label: "Repair disk", run: () => repairDisk(pane) },
      { label: "Put image on card…", run: () => placeImageOnCard(pane) },
      { label: "Create HD on card…", run: () => createHdOnCard(pane) },
    );
    if (p.dirPath.length === 0 && p.selectedIndexes.length === 1) {
      cmds.push({ label: "Set root slot 5", run: () => setSlot5On(pane) });
    }
  }
  return cmds;
}

let sheetDismissed = false;

function notePending(pane: PaneId, moves: SlotMove[]) {
  if (moves.length === 0) return;
  const p = state[pane];
  p.pending.push(...moves);
  p.pendingHold = false;
  if (p.pendingTimer !== null) window.clearTimeout(p.pendingTimer);
  const dialog = el<HTMLDialogElement>("#sheet");
  if (dialog.open) {
    sheetDismissed = true;
    dialog.close();
  }
  p.pendingTimer = window.setTimeout(() => {
    p.pendingTimer = null;
    if (!p.pendingHold && p.pending.length > 0) void promptBanks(pane);
  }, 700);
  renderDiskHead(pane);
}

async function promptBanks(pane: PaneId) {
  const p = state[pane];
  const count = p.pending.length;
  const name = p.facts?.label ?? "This disk";
  const update = await askSheet(
    `${name} · ${count} file${count === 1 ? "" : "s"} moved. Update the banks on this disk?`,
    [],
    "Update banks",
    "Later",
  );
  if (sheetDismissed) {
    sheetDismissed = false;
    return;
  }
  if (update) await applyPending(pane);
  else {
    p.pendingHold = true;
    renderDiskHead(pane);
  }
}

async function applyPending(pane: PaneId) {
  const p = state[pane];
  if (!p.imagePath || p.pending.length === 0) return;
  const n = await api.volApplySlots(p.imagePath, p.pending);
  p.pending = [];
  p.pendingHold = false;
  renderDiskHead(pane);
  setStatus(`Updated ${n} bank track${n === 1 ? "" : "s"}.`);
}

async function leaveDisk(pane: PaneId) {
  const p = state[pane];
  if (p.pendingTimer !== null) {
    window.clearTimeout(p.pendingTimer);
    p.pendingTimer = null;
  }
  if (p.pending.length === 0) return;
  const update = await askSheet(
    "The banks on this disk still use the old file order. Update them before leaving?",
    [],
    "Update banks",
    "Later",
  );
  if (update) await applyPending(pane);
  else {
    p.pending = [];
    p.pendingHold = false;
  }
}

async function onDropRow(pane: PaneId, index: number, fileType: string, name: string, ev: DragEvent) {
  const raw = ev.dataTransfer?.getData("application/x-ensiq");
  if (!raw) return;
  const drag = JSON.parse(raw) as {
    pane: PaneId;
    dirPath?: string[];
    indexes?: number[];
    image?: string | null;
    paths?: string[];
  };
  if (pane === "left") {
    setStatus("The source disk is read-only.", true);
    return;
  }
  const p = state[pane];
  const sameList =
    drag.indexes &&
    drag.pane === pane &&
    drag.image === p.imagePath &&
    JSON.stringify(drag.dirPath ?? []) === JSON.stringify(p.dirPath);
  try {
    if (sameList && drag.indexes) {
      if (fileType === "os" && index === 0 && p.dirPath.length === 0) return;
      if (fileType === "dir") {
        await api.volMove(p.imagePath!, p.dirPath, drag.indexes, name);
        await refreshPane(pane);
        setStatus(`Moved into ${name}. Banks on this disk follow the files.`);
        return;
      }
      const from = drag.indexes[0];
      if (from === undefined || from === index || !p.imagePath) return;
      const moves = await api.volReorder(p.imagePath, p.dirPath, from, index);
      notePending(pane, moves);
      await refreshPane(pane);
      return;
    }
    if (drag.paths && drag.pane) {
      state[drag.pane].selectedPaths = drag.paths;
    }
    if (drag.indexes && drag.pane) {
      state[drag.pane].selectedIndexes = drag.indexes;
    }
    if (fileType === "dir" && p.imagePath) {
      const destDir = [...p.dirPath, name];
      const src = state[drag.pane];
      if (src.imagePath && drag.indexes) {
        await api.volCopyMany({
          src: src.imagePath,
          dst: p.imagePath,
          indexes: drag.indexes,
          srcDirPath: drag.dirPath ?? src.dirPath,
          dstDirPath: destDir,
          folderDepth: destDir.length,
          rewriteBanks: true,
        });
        if (ev.altKey && drag.pane !== "left") {
          await api.volRemove(src.imagePath, drag.dirPath ?? src.dirPath, drag.indexes);
        }
        await refreshPane(pane);
        if (ev.altKey && drag.pane !== "left") await refreshPane(drag.pane);
        return;
      }
    }
    await copySelection(drag.pane, ev.altKey);
  } catch (e) {
    setStatus(String(e), true);
  }
}

function wirePane(pane: PaneId) {
  const root = el<HTMLElement>(`#pane-${pane}`);
  root.addEventListener("dragover", (ev) => ev.preventDefault());
  root.addEventListener("drop", (ev) => {
    if ((ev.target as HTMLElement).closest("tr")) return;
    ev.preventDefault();
    const raw = ev.dataTransfer?.getData("application/x-ensiq");
    if (!raw) return;
    const drag = JSON.parse(raw) as { pane: PaneId; paths?: string[]; indexes?: number[] };
    if (drag.pane === pane) return;
    if (drag.paths) state[drag.pane].selectedPaths = drag.paths;
    if (drag.indexes) state[drag.pane].selectedIndexes = drag.indexes;
    void copySelection(drag.pane, ev.altKey);
  });
  el(`#volume-${pane}`).addEventListener("click", (ev) => {
    ev.stopPropagation();
    const rect = (ev.currentTarget as HTMLElement).getBoundingClientRect();
    openMenu(pane, rect.left, rect.bottom, volumeCommands(pane));
  });
  el(`#pending-${pane}`).addEventListener("click", () => void promptBanks(pane));
}

window.addEventListener("DOMContentLoaded", () => {
  wirePane("left");
  wirePane("right");
  el("#about-btn").addEventListener("click", () => showAbout());
  el("#show-left").addEventListener("click", () => {
    document.body.classList.remove("show-right");
    el("#show-left").setAttribute("aria-selected", "true");
    el("#show-right").setAttribute("aria-selected", "false");
  });
  el("#show-right").addEventListener("click", () => {
    document.body.classList.add("show-right");
    el("#show-left").setAttribute("aria-selected", "false");
    el("#show-right").setAttribute("aria-selected", "true");
  });
  document.addEventListener("click", (ev) => {
    if (!(ev.target as HTMLElement).closest("#menu")) hideMenu();
  });
  renderPane("left");
  renderPane("right");
});