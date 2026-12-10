import {
  Button as NativeButton,
  StatusItem,
  type StatusItemProps,
  type StatusMenuItem,
  Text,
  View,
  Window,
} from "dekto";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { blockJs } from "../stall.js";

/**
 * `examples/gallery/assets/icons/ring.png`: 36 px square, an orange ring around a blue
 * dot on transparency. As a template only its alpha counts, so it draws in the menu
 * bar's ink; with `template: false` it keeps its two colours. `pnpm gallery` runs
 * `dist/gallery.js`, which has no assets folder beside it, so there the PNG cannot load
 * and the item shows its title, or the app's name without one.
 */
const ICON = "icons/ring.png";

/** What the second item shows; "Change second icon" steps through them in order. */
const SECOND_LOOKS: readonly {
  readonly name: string;
  readonly props: Pick<StatusItemProps, "icon" | "title">;
}[] = [
  { name: "template PNG", props: { icon: { bundle: ICON } } },
  {
    name: "colour PNG",
    props: { icon: { bundle: ICON, template: false } },
  },
  {
    name: "missing PNG",
    props: { icon: { bundle: "icons/missing.png" }, title: "Two" },
  },
  { name: "title only", props: { title: "Two" } },
];

/** How long the second item's timed relabel and removal each wait, in ms. */
const CHURN_DELAY = 3000;

/** The window the status menu's "Show window" commands open. */
function StatusWindow(props: { onClose: () => void }): ReactNode {
  const styles = useStyles();
  return (
    <Window
      title="Menu bar icon window"
      width={360}
      height={160}
      onRequestClose={props.onClose}
    >
      <View style={styles.page}>
        <Text style={{ fontSize: 13 }}>
          Opened from the star's menu in the menu bar.
        </Text>
        <NativeButton title="Close" onPress={props.onClose} />
      </View>
    </Window>
  );
}

export function StatusItemSection(): ReactNode {
  const styles = useStyles();
  const [count, setCount] = useState(0);
  const [counting, setCounting] = useState(false);
  // An index into SECOND_LOOKS while the second item is shown.
  const [second, setSecond] = useState<number | null>(null);
  const [relabelled, setRelabelled] = useState(false);
  const [windowOpen, setWindowOpen] = useState(false);
  const [last, setLast] = useState("none");
  const churn = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  // Off at launch, so the gallery commits nothing on its own until asked.
  useEffect(() => {
    if (!counting) return;
    // One timeout per tick, armed again by the count it sets.
    const tick = setTimeout(() => setCount(count + 1), 1000);
    return () => clearTimeout(tick);
  }, [counting, count]);

  useEffect(() => () => clearTimeout(churn.current), []);

  const showSecond = (look: number | null) => {
    clearTimeout(churn.current);
    setRelabelled(false);
    setSecond(look);
  };

  const command = (name: string, run?: () => void) => () => {
    run?.();
    setLast(name);
  };

  const menu: StatusMenuItem[] = [
    {
      label: "Count every second",
      checked: counting,
      onSelect: command("Count every second", () => setCounting(!counting)),
    },
    {
      label: "Reset count",
      onSelect: command("Reset count", () => setCount(0)),
    },
    {
      label: "Unavailable command",
      disabled: true,
      onSelect: command("Unavailable command (must never run)"),
    },
    { type: "separator" },
    {
      label: "More",
      items: [
        { label: "Say hello", onSelect: command("More › Say hello") },
        {
          label: "Deeper",
          items: [
            {
              label: "Deepest",
              onSelect: command("More › Deeper › Deepest"),
            },
          ],
        },
      ],
    },
    { type: "separator" },
    {
      label: "Show window…",
      activates: true,
      onSelect: command("Show window…", () => setWindowOpen(true)),
    },
    {
      label: "Show window without activating…",
      onSelect: command("Show window without activating…", () =>
        setWindowOpen(true),
      ),
    },
    { type: "separator" },
    { role: "open" },
    { role: "quit" },
  ];

  const look = second === null ? undefined : SECOND_LOOKS[second];
  const hello = relabelled ? "Say hello (relabelled)" : "Say hello";

  return (
    <Card number={48} title="Menu bar icon" accent={accents.focus}>
      <Text style={styles.caption}>
        A star in the menu bar's status area, titled with a counter. Its menu
        opens natively even while JS is busy.
      </Text>
      <StatusItem
        icon={{ symbol: "star.fill" }}
        title={String(count)}
        tooltip="Dekto gallery: card 48"
        accessibilityLabel="Gallery star"
        menu={menu}
      />
      {look ? (
        <StatusItem
          {...look.props}
          tooltip="Dekto gallery: second item"
          accessibilityLabel="Gallery second item"
          menu={[
            { label: hello, onSelect: command(`Second › ${hello}`) },
            {
              label: "Relabel in 3 s, remove 3 s later",
              onSelect: command("Second › Relabel, then remove", () => {
                clearTimeout(churn.current);
                churn.current = setTimeout(() => {
                  setRelabelled(true);
                  churn.current = setTimeout(
                    () => showSecond(null),
                    CHURN_DELAY,
                  );
                }, CHURN_DELAY);
              }),
            },
          ]}
        />
      ) : null}
      {windowOpen ? (
        <StatusWindow onClose={() => setWindowOpen(false)} />
      ) : null}
      <View style={styles.wrappingRow}>
        <NativeButton
          title={counting ? "Stop counting" : "Start counting"}
          onPress={() => setCounting(!counting)}
        />
        <NativeButton
          title={second === null ? "Add second item" : "Remove second item"}
          onPress={() => showSecond(second === null ? 0 : null)}
        />
        <NativeButton
          title="Change second icon"
          disabled={second === null}
          onPress={() =>
            setSecond(
              second === null ? null : (second + 1) % SECOND_LOOKS.length,
            )
          }
        />
        <NativeButton title="Busy JS 3 s" onPress={() => blockJs(3000)} />
      </View>
      <Text>{`Count: ${count} · counting ${counting ? "on" : "off"}`}</Text>
      <Text>{`Second item: ${look?.name ?? "none"}`}</Text>
      <Text>{`Window: ${windowOpen ? "open" : "closed"}`}</Text>
      <Text>{`Last command: ${last}`}</Text>
    </Card>
  );
}
