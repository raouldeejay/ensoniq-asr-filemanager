import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

export type EntryRow = {
  index: number;
  name: string;
  file_type: string;
  size_blocks: number;
  is_presentation_slot: boolean;
  badge: string | null;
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
};

export type CapacityPreview = {
  size_bytes: number;
  capacity_class: string;
  message: string;
};

export async function pickFile(title: string, directory = false): Promise<string | null> {
  const path = await open({
    title,
    directory,
    multiple: false,
  });
  if (path === null) return null;
  return Array.isArray(path) ? path[0] : path;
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
  zuluCreateHd: (cardDir: string, id: number, size: number, force: boolean) =>
    invoke<{ path: string; capacity_class: string }>("zulu_create_hd", {
      cardDir,
      id,
      size: size,
      label: null,
      allocateOnly: null,
      seedDirs: true,
      force,
    }),
  volFormat: (path: string, size: number, force: boolean) =>
    invoke<{ path: string; size: number; capacity_class: string }>("vol_format", {
      path,
      size,
      label: null,
      force,
    }),
  capacityPreview: (sizeBytes: number) =>
    invoke<CapacityPreview>("capacity_preview", { sizeBytes }),
};