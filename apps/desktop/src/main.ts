import { api, pickFile, type BootMetaRow, type VolLsJson } from "./api";

type PaneId = "left" | "right";

type PaneState = {
  label: string;
  imagePath: string | null;
  cardDir: string | null;
  dirPath: string[];
  listing: VolLsJson | null;
  bootMeta: BootMetaRow | null;
  selectedIndex: number | null;
  writePolicy: string | null;
};

function emptyPane(label: string): PaneState {
  return {
    label,
    imagePath: null,
    cardDir: null,
    dirPath: [],
    listing: null,
    bootMeta: null,
    selectedIndex: null,
    writePolicy: null,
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
  if (!p.imagePath) {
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

  pathEl.textContent = p.imagePath ?? "(no volume)";
  const parts: string[] = [];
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
  if (!p.listing) return;

  for (const entry of p.listing.entries) {
    const tr = document.createElement("tr");
    if (p.selectedIndex === entry.index) tr.classList.add("selected");
    if (entry.is_presentation_slot) tr.classList.add("slot5");
    tr.dataset.index = String(entry.index);
    tr.dataset.type = entry.file_type;
    tr.dataset.name = entry.name;
    tr.innerHTML = `
      <td>${entry.index}</td>
      <td>${escapeHtml(entry.name)}</td>
      <td>${entry.file_type}</td>
      <td>${entry.size_blocks}</td>
      <td>${entry.badge ? escapeHtml(entry.badge) : entry.is_presentation_slot ? "#5" : ""}</td>
    `;
    tr.addEventListener("click", () => {
      p.selectedIndex = entry.index;
      renderPane(pane);
    });
    tr.addEventListener("dblclick", async () => {
      if (entry.file_type === "dir" && entry.name) {
        p.dirPath = [...p.dirPath, entry.name];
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

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

async function openImageOnPane(pane: PaneId) {
  const path = await pickFile("Open Ensoniq source or .img");
  if (!path) return;
  try {
    const summary = await api.openSource(path);
    const p = state[pane];
    p.cardDir = null;
    p.dirPath = [];
    p.selectedIndex = null;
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
    setStatus(`Opened on ${pane}: ${p.imagePath}`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function openZuluCard(pane: PaneId) {
  const cardDir = await pickFile("Open ZuluSCSI card folder", true);
  if (!cardDir) return;
  try {
    const images = await api.zuluList(cardDir);
    state[pane].cardDir = cardDir;
    const listEl = el<HTMLSelectElement>(`#zulu-pick-${pane}`);
    listEl.innerHTML = "";
    for (const img of images) {
      const opt = document.createElement("option");
      opt.value = img.path;
      opt.textContent = `HD${img.id} (${img.kind}) ${img.label_hint ?? ""}`.trim();
      listEl.appendChild(opt);
    }
    listEl.hidden = images.length === 0;
    if (images.length > 0) {
      state[pane].imagePath = images[0].path;
      state[pane].writePolicy = "writable_raw";
      state[pane].dirPath = [];
      await refreshPane(pane);
    }
    setStatus(`Zulu card ${cardDir}: ${images.length} image(s)`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function onZuluPickChange(pane: PaneId) {
  const sel = el<HTMLSelectElement>(`#zulu-pick-${pane}`);
  state[pane].imagePath = sel.value;
  state[pane].dirPath = [];
  await refreshPane(pane);
}

async function copyLeftToRight() {
  const src = state.left;
  const dst = state.right;
  if (!src.imagePath || !dst.imagePath || src.selectedIndex === null) {
    setStatus("Select a source file and open destination volume.", true);
    return;
  }
  const entry = src.listing?.entries.find((e) => e.index === src.selectedIndex);
  if (!entry || entry.file_type === "empty" || entry.file_type === "dir") {
    setStatus("Select a non-empty file entry to copy.", true);
    return;
  }
  const rewrite = el<HTMLInputElement>("#rewrite-banks").checked;
  const name = el<HTMLInputElement>("#copy-name").value.trim() || entry.name;
  try {
    const row = await api.volCp({
      src: src.imagePath,
      dst: dst.imagePath,
      srcIndex: src.selectedIndex,
      name,
      rewriteBanks: rewrite,
      srcDirPath: src.dirPath,
      dstDirPath: dst.dirPath,
    });
    setStatus(`Copied to slot ${row.dst_index} as ${row.name}`);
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
    setStatus(`Root #5 presentation: ${p.bootMeta.presentation_badge}`);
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

async function formatDest() {
  const path = await pickFile("Save / format new .img");
  if (!path) return;
  const gib = Number(el<HTMLInputElement>("#size-gib").value) || 2;
  const sizeBytes = Math.floor(gib * 1024 * 1024 * 1024);
  const force = el<HTMLInputElement>("#force-large").checked;
  try {
    const row = await api.volFormat(path, sizeBytes, force);
    state.right.imagePath = row.path;
    state.right.dirPath = [];
    await refreshPane("right");
    setStatus(`Formatted ${row.path} (${row.capacity_class})`);
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function createHdOnCard() {
  const pane = state.left.cardDir ? "left" : state.right.cardDir ? "right" : null;
  if (!pane) {
    setStatus("Open a Zulu card folder on a pane first.", true);
    return;
  }
  const cardDir = state[pane].cardDir!;
  const id = Number(el<HTMLInputElement>("#hd-id").value);
  const gib = Number(el<HTMLInputElement>("#size-gib").value) || 2;
  const sizeBytes = Math.floor(gib * 1024 * 1024 * 1024);
  const force = el<HTMLInputElement>("#force-large").checked;
  try {
    const row = await api.zuluCreateHd(cardDir, id, sizeBytes, force);
    setStatus(`Created ${row.path} (${row.capacity_class})`);
    await openZuluCard(pane);
  } catch (e) {
    setStatus(String(e), true);
  }
}

function wirePane(pane: PaneId) {
  el(`#open-file-${pane}`).addEventListener("click", () => openImageOnPane(pane));
  el(`#open-card-${pane}`).addEventListener("click", () => openZuluCard(pane));
  el(`#zulu-pick-${pane}`).addEventListener("change", () => onZuluPickChange(pane));
  el(`#set-slot5-${pane}`).addEventListener("click", () => setSlot5On(pane));
}

window.addEventListener("DOMContentLoaded", () => {
  wirePane("left");
  wirePane("right");
  el("#copy-btn").addEventListener("click", () => copyLeftToRight());
  el("#format-btn").addEventListener("click", () => formatDest());
  el("#create-hd-btn").addEventListener("click", () => createHdOnCard());
  el("#size-gib").addEventListener("input", () => previewCapacity());
  previewCapacity();
  renderPane("left");
  renderPane("right");
});