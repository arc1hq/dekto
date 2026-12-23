import { SegmentedControl, Tabs, Text, TextInput, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

/**
 * Track widths for the narrow Tabs and SegmentedControl, each near the content width of
 * a side-by-side card in the gallery window named beside it, (W − 44) / 3 − 22 pt. Since
 * gal-1 the columns stack below a 960 pt window, so no window shows these tracks any
 * more; desk-9..12 read their cuts at the AX widths 196.5, 150 and 63.5 pt. Those cards
 * were 283⅓, 196⅔, 150 and 63⅓ pt, but a declared width is rounded to whole device
 * pixels, so no width reproduces a third of a point at 2x. At 196.5 pt, a third of a device
 * pixel narrower than the 700 pt card, Draft's room is 32.620 pt against its 32.628 pt
 * label, so it shows "Dr…" where the 700 pt card showed "Draft" (tz-7). In a stacked
 * card narrower than a width (254 pt in a 300 pt window), the frame's 100 % maximum
 * holds it to the card.
 */
const trackWidths = [
  { label: "283", width: 283 }, // 960 pt window
  { label: "196.5", width: 196.5 }, // near the 700 pt card (196⅔): "Dr…", "Previ…", "Settings" (tz-7)
  { label: "150", width: 150 }, // 560 pt: "D…", "Pre…", "Set…"
  { label: "63.5", width: 63.5 }, // 300 pt: no glyphs, every segment inside
];

const trackWidthLabels = trackWidths.map(({ label }) => label);

// One style per width, so a rerender at the same width declares the same object.
const frames = trackWidths.map(({ width }) => ({
  width,
  maxWidth: "100%" as const,
  gap: 6,
}));

// The labels of the Document tabs above, so the desk expectations carry over; the
// panels are empty, since only the bar is under test.
const narrowTabs = [
  { key: "draft", title: "Draft" },
  { key: "preview", title: "Preview" },
  { key: "settings", title: "Settings" },
];

// Card 28's Density labels, all enabled, so the last segment can be selected too.
const narrowDensity = ["Tight", "Regular", "Roomy", "Spacious"];

export function TabsSection(): ReactNode {
  const styles = useStyles();
  // 150 pt, the 560 pt window's case, where every title is cut.
  const [track, setTrack] = useState(2);
  const [density, setDensity] = useState(0);
  return (
    <Card number={33} title="Tabs" accent={accents.controls}>
      <Text style={styles.caption}>
        Switch tabs with Left and Right. The draft stays mounted while hidden.
      </Text>
      <Tabs
        accessibilityLabel="Document tabs"
        style={{ gap: 6 }}
        items={[
          {
            key: "draft",
            title: "Draft",
            children: (
              // About 622 pt of text: it fits the stacked field at 700 pt and overflows
              // it below about 682 pt and in every side-by-side card, so a desk check sees
              // where an unfocused field shows its text from (ti-1) without typing.
              <TextInput
                defaultValue="This draft survives tab switches: type a few words here, then open Preview or Settings and come back."
                accessibilityLabel="Tabs draft"
                style={styles.field}
                focusStyle={styles.fieldFocus}
              />
            ),
          },
          {
            key: "preview",
            title: "Preview",
            children: <Text>Preview your document here.</Text>,
          },
          {
            key: "settings",
            title: "Settings",
            children: <Text>Document settings.</Text>,
          },
        ]}
      />
      <Text style={styles.caption}>
        Track width in pt: a side-by-side card's width in a 960, 700, 560 or 300
        pt window. Cut labels stay inside their segments.
      </Text>
      <SegmentedControl
        accessibilityLabel="Track width"
        values={trackWidthLabels}
        selectedIndex={track}
        onValueChange={(_value, index) => setTrack(index)}
      />
      <View style={frames[track]}>
        <Tabs accessibilityLabel="Narrow tabs" items={narrowTabs} />
        <SegmentedControl
          accessibilityLabel="Narrow density"
          values={narrowDensity}
          selectedIndex={density}
          onValueChange={(_value, index) => setDensity(index)}
        />
      </View>
    </Card>
  );
}
