import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { Handoff as Sent, Inspection, Job, Progress, Ring, Tool } from "./contract";

/** ring: the ID of a ring for the main window. Then tool is null. TODO: the contract does not have this field yet. */
export type Handoff = Sent & { ring?: string };

const tauri = {
  listTools: () => invoke<Tool[]>("list_tools"),
  inspect: (paths: string[]) => invoke<Inspection>("inspect", { paths }),
  openMain: (handoff: Handoff) => invoke<void>("open_main", { handoff }),
  setBusy: (busy: boolean, failed: boolean) => invoke<void>("set_busy", { busy, failed }),
  takeHandoff: () => invoke<Handoff | null>("take_handoff"),
  onHandoff: async (receive: () => void) => void (await listen("handoff", receive)),
  run(job: Job, onProgress: (p: Progress) => void) {
    const progress = new Channel<Progress>();
    progress.onmessage = onProgress;
    return invoke<string[]>("run", { job, progress });
  },
  cancel: (id: string) => invoke<void>("cancel", { id }),
  nextTools: (paths: string[], steps: string[]) => invoke<string[]>("next_tools", { paths, steps }),
  listRings: () => invoke<Ring[]>("list_rings"),
  saveRing: (ring: Ring) => invoke<Ring>("save_ring", { ring }),
  deleteRing: (id: string) => invoke<void>("delete_ring", { id }),
  pageCount: (path: string, password?: string) => invoke<number>("page_count", { path, password }),
  preview: (path: string, page: number, password?: string) => invoke<ArrayBuffer>("preview", { path, page, password }),
  pickFiles: async () => (await open({ multiple: true })) ?? [],
  pickFolder: () => open({ directory: true }),
  reveal: (paths: string[]) => revealItemInDir(paths),
  /** over: files are above the window. drop: the user dropped the files. */
  async onFiles(over: (active: boolean) => void, drop: (paths: string[]) => void) {
    await getCurrentWebview().onDragDropEvent(({ payload }) => {
      over(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") drop(payload.paths);
    });
  },
};

export type Backend = typeof tauri;

// The production build removes the mock, because DEV is a constant.
export const backend: Backend = import.meta.env.DEV && !isTauri() ? (await import("./mock")).mock : tauri;
