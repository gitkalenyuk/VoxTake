import { ask as nativeAsk, open as nativeOpen, save as nativeSave } from "@tauri-apps/plugin-dialog";
import { isTauri } from "./api";
import { toast } from "./ui";

// Browsers host the interactive layout preview. Local files belong to the desktop app.
export const ask: typeof nativeAsk = (message, options) =>
  isTauri ? nativeAsk(message, options) : Promise.resolve(window.confirm(message));

function desktopOnly(): Promise<null> {
  toast("Файли доступні у настільній програмі VoxTake", "info");
  return Promise.resolve(null);
}
export const open: typeof nativeOpen = isTauri ? nativeOpen : desktopOnly;
export const save: typeof nativeSave = isTauri ? nativeSave : desktopOnly;
