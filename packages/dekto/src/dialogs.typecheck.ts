import { useState } from "react";
import {
  Dialogs,
  type DroppedFile,
  type FileHandle,
  Files,
  type ImageProps,
  type PickedFile,
  type SaveTarget,
  useDialogs,
} from "./index.js";

// Picks, save targets, listed entries and dropped files share one handle type, which
// Image takes as `{ dropped }` and every Files call takes.
export function sources(
  picked: PickedFile,
  target: SaveTarget,
  dropped: DroppedFile,
): ImageProps["source"][] {
  return [
    { dropped: picked.handle },
    { dropped: target.handle },
    { dropped: dropped.handle },
  ];
}

export async function useEditor(): Promise<string> {
  const dialogs = useDialogs();
  const [target, setTarget] = useState<FileHandle | null>(null);
  const picked = await dialogs.open({ types: ["txt"], writable: true });
  const file = picked?.[0];
  if (!file) return "";
  setTarget(file.handle);
  const text = await Files.readText(file.handle);
  const folder = await Files.list(file.handle);
  const entry = folder.entries[0];
  // The bytes fit a Blob as they are: they are never over a SharedArrayBuffer.
  if (entry) new File([await Files.readBytes(entry.handle)], entry.name);
  const saved = await Dialogs.save({ defaultName: "Untitled.txt" });
  if (saved) await Files.writeText(saved.handle, text);
  if (target !== null) await Files.writeBytes(target, new Uint8Array(0));
  // @ts-expect-error: a handle is native's; a bare number is not one.
  await Files.readText(7);
  // @ts-expect-error: picks are read-only results.
  file.name = "renamed";
  // @ts-expect-error: types are extensions, a list of strings.
  await Dialogs.open({ types: "png" });
  // @ts-expect-error: save has no multiple option.
  await dialogs.save({ multiple: true });
  return text;
}
