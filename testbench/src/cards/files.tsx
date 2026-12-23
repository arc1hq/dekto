import {
  type Dialogs,
  type FileHandle,
  Files,
  Image,
  Button as NativeButton,
  type PickedFile,
  type SaveTarget,
  Text,
  useDialogs,
  View,
  Window,
} from "@dekto/core";
import { type ReactNode, useRef, useState } from "react";
import { accents, Card, codeOf, useStyles } from "../kit.js";

/**
 * What Open text file offers. macOS knows no `.dekto` type, so the panel filters by a
 * dynamic one: a `.dekto` file must be choosable and a `.png` greyed out.
 */
const TEXT_TYPES = ["txt", "md", "dekto"];
const IMAGE_TYPES = ["png", "jpg", "jpeg"];
/** How many of an opened text file's lines the card shows. */
const PREVIEW_LINES = 3;
/**
 * The most UTF-16 units of them it shows. A file of up to 16 MiB may be one line, and
 * one Text holds at most 1 MiB (dekto-core's MAX_TEXT_BYTES).
 */
const PREVIEW_CHARACTERS = 300;
/** How many picked or listed images the card shows. */
const THUMBNAILS = 4;
/** Save As's name, bare: the panel adds `.txt`, the first of its types. */
const DEFAULT_NAME = "Gallery note";

/** What the card's `save`th write puts in the save target. */
function note(save: number): string {
  return `Dekto gallery note, save ${save}.\nCard 49 wrote this file; Save again replaces it.\n`;
}

/** The first lines of `content`, cut first to PREVIEW_CHARACTERS without halving a pair. */
function preview(content: string): string {
  const head = content.slice(0, PREVIEW_CHARACTERS);
  const last = head.charCodeAt(head.length - 1);
  // A cut after a high surrogate would leave half a character.
  const whole = last >= 0xd800 && last <= 0xdbff ? head.slice(0, -1) : head;
  return whole.split("\n").slice(0, PREVIEW_LINES).join("\n");
}

function isImage(entry: PickedFile): boolean {
  return entry.kind === "file" && /\.(png|jpe?g)$/i.test(entry.name);
}

/** The card's dialog actions, run on whichever window's dialogs a button passes. */
interface DialogActions {
  readonly openText: (dialogs: Dialogs) => void;
  readonly saveAs: (dialogs: Dialogs) => void;
}

/** The first few of `files` as images, each keyed by its handle. */
function Thumbnails(props: {
  files: readonly PickedFile[];
  onError: (code: string) => void;
}): ReactNode {
  const styles = useStyles();
  return (
    <View style={styles.wrappingRow}>
      {props.files.slice(0, THUMBNAILS).map((file) => (
        <Image
          key={file.handle}
          source={{ dropped: file.handle }}
          resizeMode="contain"
          style={{ width: 64, height: 64 }}
          onError={(event) => props.onError(event.code)}
        />
      ))}
    </View>
  );
}

/**
 * The secondary window's content. `useDialogs` here gives this window's dialogs, so its
 * panels sheet on it while the main window stays usable.
 */
function FilesWindowContent(props: DialogActions): ReactNode {
  const styles = useStyles();
  const dialogs = useDialogs();
  return (
    <View style={styles.page}>
      <Text style={{ fontSize: 13 }}>Files window</Text>
      <Text style={styles.caption}>
        These panels sheet on this window. The card in the main window shows
        what they bring back.
      </Text>
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Open text file here…"
          onPress={() => props.openText(dialogs)}
        />
        <NativeButton
          title="Save As here…"
          onPress={() => props.saveAs(dialogs)}
        />
      </View>
    </View>
  );
}

export function FilesSection(): ReactNode {
  const styles = useStyles();
  // Outside any <Window>: the main window's dialogs.
  const dialogs = useDialogs();
  const [text, setText] = useState<{
    readonly name: string;
    readonly characters: number;
    readonly preview: string;
  } | null>(null);
  const [images, setImages] = useState<readonly PickedFile[]>([]);
  const [target, setTarget] = useState<SaveTarget | null>(null);
  const [saved, setSaved] = useState("none");
  const [folder, setFolder] = useState<{
    readonly name: string;
    readonly total: number;
    readonly images: readonly PickedFile[];
  } | null>(null);
  const [windowOpen, setWindowOpen] = useState(false);
  const [result, setResult] = useState("none");
  const [error, setError] = useState("none");
  // Numbers each write, so a read back shows which one landed.
  const saves = useRef(0);

  /** Runs `action`, showing what it resolves, "cancelled" for null, or its code. */
  const run = (action: () => Promise<string | null>) => {
    action().then(
      (outcome) => setResult(outcome ?? "cancelled"),
      (reason: unknown) => setError(codeOf(reason)),
    );
  };

  const write = async (handle: FileHandle, name: string) => {
    saves.current++;
    const save = saves.current;
    await Files.writeText(handle, note(save));
    // A save target becomes readable once a write to it succeeded.
    const back = await Files.readText(handle);
    setSaved(`${name} · save ${save} · read back "${back.split("\n", 1)[0]}"`);
    return `saved ${name}`;
  };

  const actions: DialogActions = {
    openText: (on) =>
      run(async () => {
        const file = (await on.open({ types: TEXT_TYPES }))?.[0];
        if (file === undefined) return null;
        const content = await Files.readText(file.handle);
        setText({
          name: file.name,
          characters: content.length,
          preview: preview(content),
        });
        return `opened ${file.name}`;
      }),
    saveAs: (on) =>
      run(async () => {
        const chosen = await on.save({
          defaultName: DEFAULT_NAME,
          types: ["txt"],
        });
        if (chosen === null) return null;
        setTarget(chosen);
        return write(chosen.handle, chosen.name);
      }),
  };

  const openImages = () =>
    run(async () => {
      const picked = await dialogs.open({ multiple: true, types: IMAGE_TYPES });
      if (picked === null) return null;
      setImages(picked);
      return `picked ${picked.length} images`;
    });

  const openFolder = () =>
    run(async () => {
      const chosen = (await dialogs.open({ files: false, folders: true }))?.[0];
      if (chosen === undefined) return null;
      const listing = await Files.list(chosen.handle);
      setFolder({
        name: chosen.name,
        total: listing.total,
        images: listing.entries.filter(isImage),
      });
      return `listed ${chosen.name}`;
    });

  return (
    <Card number={49} title="Files" accent={accents.sections}>
      <Text style={styles.caption}>
        Open and save panels and the Files API. A pick is a handle: the card
        reads, writes and lists through it and never sees a path. One panel at a
        time per app: a second asks for busy.
      </Text>
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Open text file…"
          onPress={() => actions.openText(dialogs)}
        />
        <NativeButton title="Open images…" onPress={openImages} />
        <NativeButton
          title="Save As…"
          onPress={() => actions.saveAs(dialogs)}
        />
        <NativeButton
          title="Save again"
          onPress={() =>
            target === null
              ? actions.saveAs(dialogs)
              : run(() => write(target.handle, target.name))
          }
        />
        <NativeButton title="Open folder…" onPress={openFolder} />
        <NativeButton
          title="Open two at once"
          onPress={() => {
            actions.openText(dialogs);
            actions.openText(dialogs);
          }}
        />
        <NativeButton
          title="Show or close files window"
          onPress={() => setWindowOpen(!windowOpen)}
        />
      </View>
      <Text>
        {text === null
          ? "Text file: none"
          : `Text file: ${text.name} · ${text.characters} characters`}
      </Text>
      {text === null ? null : (
        <Text style={styles.caption}>{text.preview}</Text>
      )}
      <Text>{`Images: ${images.map((file) => file.name).join(", ") || "none"}`}</Text>
      {images.length === 0 ? null : (
        <Thumbnails files={images} onError={setError} />
      )}
      <Text>{`Saved: ${saved}`}</Text>
      <Text>
        {folder === null
          ? "Folder: none"
          : `Folder: ${folder.name} · ${folder.total} entries · ${folder.images.length} images`}
      </Text>
      {folder === null ? null : (
        <Thumbnails files={folder.images} onError={setError} />
      )}
      <Text>{`Files window: ${windowOpen ? "open" : "closed"}`}</Text>
      <Text>{`Last result: ${result}`}</Text>
      <Text>{`Last error: ${error}`}</Text>
      {windowOpen ? (
        <Window
          title="Files window"
          width={380}
          height={180}
          onRequestClose={() => setWindowOpen(false)}
        >
          <FilesWindowContent {...actions} />
        </Window>
      ) : null}
    </Card>
  );
}
