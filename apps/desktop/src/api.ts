import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";

export type EntryRow = {
  index: number;
  name: string;
  file_type: string;
  size_blocks: number;
  is_presentation_slot: boolean;
  badge: string | null;
};

export type BankTrackRow = {
  label: string;
  device: number;
  disk_name: string;
  slots: number[];
  resolved: string | null;
};

export type BankMapRow = {
  this_device: number;
  this_disk: string;
  tracks: BankTrackRow[];
};

export type VolLsJson = {
  path: string;
  dir: string;
  used: number;
  max: number;
  presentation_badge: string | null;
  entries: EntryRow[];
};

export type BootMetaRow = {
  os_present: boolean;
  disk_os_version: [number, number] | null;
  rom_os_version: [number, number] | null;
  presentation_badge: string;
  presentation_role: string;
  root_slot5: EntryRow | null;
  advisories: string[];
};

export type OpenRow = {
  path: string;
  kind: string;
  write_policy: string;
  used: number | null;
  max: number | null;
  payload: number | null;
  volume_path: string | null;
};

export type ZuluImageRow = {
  id: number;
  kind: string;
  path: string;
  label_hint: string | null;
  device_id: number | null;
  volume_label: string | null;
  expected_device: number;
  notes: string[];
};

export type CapacityPreview = {
  size_bytes: number;
  capacity_class: string;
  message: string;
};

type DialogFilter = { name: string; extensions: string[] };

export async function pickFile(
  title: string,
  directory = false,
  filters?: DialogFilter[],
): Promise<string | null> {
  const path = await open({
    title,
    directory,
    multiple: false,
    filters,
  });
  if (path === null) return null;
  return Array.isArray(path) ? path[0] : path;
}

export async function pickNewImage(defaultPath: string): Promise<string | null> {
  const path = await save({
    title: "Create disk image",
    defaultPath,
    filters: [{ name: "Disk image", extensions: ["img"] }],
  });
  if (!path) return null;
  return path.toLowerCase().endsWith(".img") ? path : `${path}.img`;
}

export const api = {
  openSource: (path: string) => invoke<OpenRow>("open_source", { path }),
  volLs: (image: string, dirPath: string[]) =>
    invoke<VolLsJson>("vol_ls", {
      image,
      dir: null,
      dirPath,
    }),
  volCp: (args: {
    src: string;
    dst: string;
    srcIndex: number;
    name: string;
    rewriteBanks: boolean;
    srcDirPath: string[];
    dstDirPath: string[];
  }) =>
    invoke<{ dst_index: number; name: string }>("vol_cp", {
      src: args.src,
      dst: args.dst,
      srcIndex: args.srcIndex,
      srcDir: null,
      dstDir: null,
      srcDirPath: args.srcDirPath,
      dstDirPath: args.dstDirPath,
      name: args.name,
      rewriteBanks: args.rewriteBanks,
    }),
  bootMeta: (image: string) => invoke<BootMetaRow>("boot_meta", { image }),
  setSlot5: (image: string, index: number) => invoke<BootMetaRow>("set_slot5", { image, index }),
  zuluList: (cardDir: string) => invoke<ZuluImageRow[]>("zulu_list", { cardDir }),
  zuluCreateHd: (cardDir: string, id: number, size: number, force: boolean, label: string) =>
    invoke<{ path: string; capacity_class: string; contiguous: boolean }>("zulu_create_hd", {
      cardDir,
      id,
      size,
      label,
      allocateOnly: null,
      seedDirs: true,
      force,
    }),
  zuluPlaceHd: (cardDir: string, image: string, id: number, label: string) =>
    invoke<{
      path: string;
      scsi_id: number;
      device_id: number;
      label: string;
      banks: number;
      contiguous: boolean;
      repaired: boolean;
    }>("zulu_place_hd", { cardDir, image, id, label }),
  zuluCreateCard: (
    cardDir: string,
    id: number,
    size: number,
    force: boolean,
    label: string,
  ) =>
    invoke<{ path: string; image: string; capacity_class: string; contiguous: boolean }>(
      "zulu_create_card",
      {
      cardDir,
      id,
      size,
      label,
      force,
    }),
  volFormat: (path: string, size: number, force: boolean, label: string) =>
    invoke<{ path: string; size: number; capacity_class: string; contiguous: boolean }>("vol_format", {
      path,
      size,
      label,
      force,
    }),
  volRepairDirectory: (image: string) =>
    invoke<{ parents: number; junk_slots: number }>("vol_repair_directory", { image }),
  volLayoutHealth: (image: string) =>
    invoke<{
      readable: boolean;
      size_missing: boolean;
      directory_mark_missing: boolean;
      fat_mark_missing: boolean;
      files_inside_table: boolean;
      broken_chains: number;
      bad_parents: number;
    }>("vol_layout_health", { image }),
  volSetSource: (image: string | null) => invoke<void>("vol_set_source", { image }),
  volRepairLayout: (image: string) =>
    invoke<{ relocated: number; parents: number; junk_slots: number; directories: number }>("vol_repair_layout", { image }),
  installOs: (volume: string, osSource: string) =>
    invoke<void>("install_os", { volume, osSource }),
  hostLs: (path: string) =>
    invoke<{ name: string; path: string; is_dir: boolean; file_type: string }[]>("host_ls", {
      path,
    }),
  volImport: (volume: string, dirPath: string[], sources: string[], folderDepth: number) =>
    invoke<TransferRow>("vol_import", { volume, dirPath, sources, folderDepth }),
  volCopyMany: (args: {
    src: string;
    dst: string;
    indexes: number[];
    srcDirPath: string[];
    dstDirPath: string[];
    folderDepth: number;
    rewriteBanks: boolean;
  }) =>
    invoke<TransferRow>("vol_copy_many", {
      src: args.src,
      dst: args.dst,
      indexes: args.indexes,
      srcDirPath: args.srcDirPath,
      dstDirPath: args.dstDirPath,
      folderDepth: args.folderDepth,
      rewriteBanks: args.rewriteBanks,
    }),
  volFacts: (image: string) =>
    invoke<{
      label: string;
      device_id: number;
      size_bytes: number;
      free_bytes: number;
      os_present: boolean;
      disk_os_version: [number, number] | null;
      rom_os_version: [number, number] | null;
    }>("vol_facts", { image }),
  volReorder: (image: string, dirPath: string[], fromIndex: number, beforeIndex: number) =>
    invoke<{ from: number[]; to: number[] }[]>("vol_reorder", {
      image,
      dirPath,
      fromIndex,
      beforeIndex,
    }),
  volApplySlots: (image: string, moves: { from: number[]; to: number[] }[]) =>
    invoke<number>("vol_apply_slots", { image, moves }),
  volSort: (image: string, dirPath: string[]) => invoke<void>("vol_sort", { image, dirPath }),
  volRemove: (image: string, dirPath: string[], indexes: number[]) =>
    invoke<void>("vol_remove", { image, dirPath, indexes }),
  volBankMap: (image: string, dirPath: string[], index: number) =>
    invoke<BankMapRow>("vol_bank_map", { image, dirPath, index }),
  volFixBankLabels: (image: string, dirPath: string[], indexes: number[]) =>
    invoke<number>("vol_fix_bank_labels", { image, dirPath, indexes }),
  volMkdir: (image: string, dirPath: string[], name: string) =>
    invoke<string>("vol_mkdir", { image, dirPath, name }),
  volMove: (image: string, dirPath: string[], indexes: number[], folder: string) =>
    invoke<{ moved: number; folder: string }>("vol_move", { image, dirPath, indexes, folder }),
  volIdentity: (image: string) =>
    invoke<{ device_id: number; label: string }>("vol_identity", { image }),
  volSetIdentity: (image: string, deviceId: number, label: string) =>
    invoke<{ device_id: number; label: string; banks: number }>("vol_set_identity", {
      image,
      deviceId,
      label,
    }),
  volBankLabels: (image: string, dirPath: string[]) =>
    invoke<{ label: string; tracks: number }[]>("vol_bank_labels", { image, dirPath }),
  volFolderPaths: (image: string) => invoke<string[][]>("vol_folder_paths", { image }),
  volResetBanks: (
    image: string,
    dirPath: string[],
    overrideLabels: boolean,
    labelRoots: { label: string; path: string[] }[] = [],
    remapRoot?: string[],
  ) =>
    invoke<{ patched: number; skipped: number; folder: string; other_labels: string[] }>(
      "vol_reset_banks",
      { image, dirPath, overrideLabels, labelRoots, remapRoot: remapRoot ?? null },
    ),
  capacityPreview: (sizeBytes: number) =>
    invoke<CapacityPreview>("capacity_preview", { sizeBytes }),
};

export type TransferRow = {
  copied: number;
  notes: { path: string; reason: string }[];
};