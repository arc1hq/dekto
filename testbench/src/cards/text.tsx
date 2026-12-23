import { Text, TextInput, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import {
  accents,
  Card,
  counted,
  darkStyles,
  lifted,
  useStyles,
} from "../kit.js";

/** Figures whose proportional widths differ most: narrow ones, wide eights, mixed. */
const FIGURES = ["1111.11", "8888.88", "1234.56"] as const;

const TABULAR = { fontVariant: ["tabular-nums"] } as const;

export function TextSection(): ReactNode {
  const styles = useStyles();
  const link = styles === darkStyles ? lifted("#1971c2") : "#1971c2";
  const [linkPresses, setLinkPresses] = useState(0);
  return (
    <Card
      number={6}
      title="Text: runs, sizes, wrapping, alignment"
      accent={accents.text}
    >
      <Text style={styles.body}>
        {"Plain, "}
        <Text style={{ color: "#e03131" }}>red</Text>
        {", "}
        <Text style={{ fontWeight: "medium", color: "#2f9e44" }}>
          medium green
        </Text>
        {", "}
        <Text style={{ fontWeight: "bold", color: link }}>
          {"bold blue with a "}
          <Text style={{ color: "#f08c00" }}>nested orange</Text>
          {" run"}
        </Text>
        .
      </Text>
      <View style={styles.row}>
        <Text style={{ fontSize: 10 }}>10pt</Text>
        <Text style={{ fontSize: 14 }}>14pt</Text>
        <Text style={{ fontSize: 20 }}>20pt</Text>
        <Text style={{ fontSize: 28, fontWeight: "bold" }}>28pt</Text>
        <Text style={{ fontSize: 14, fontFamily: "monospace" }}>mono</Text>
      </View>
      {(["start", "center", "end"] as const).map((textAlign) => (
        <Text
          key={textAlign}
          style={{
            textAlign,
            fontSize: 12,
            lineHeight: textAlign === "center" ? 22 : 16,
            padding: 4,
            backgroundColor: "#e3fafc",
            color: "#0b7285",
          }}
        >
          {`${textAlign}-aligned paragraph that wraps across lines inside its card, line height ${textAlign === "center" ? 22 : 16}pt.`}
        </Text>
      ))}
      <Text style={styles.note}>{"Explicit\nline breaks\nstay put."}</Text>
      <Text style={styles.caption}>
        fontStyle and textDecorationLine on spans; the link underlines on hover
      </Text>
      <Text style={styles.body}>
        <Text style={{ fontStyle: "italic" }}>Italic</Text>
        {", "}
        <Text style={{ textDecorationLine: "underline" }}>underlined</Text>
        {", "}
        <Text style={{ textDecorationLine: "line-through" }}>
          struck through
        </Text>
        {", "}
        <Text
          style={{
            textDecorationLine: "underline",
            textDecorationColor: "#e03131",
          }}
        >
          red underline
        </Text>
        {" and a "}
        <Text
          style={{ color: link, cursor: "pointer" }}
          hoverStyle={{ textDecorationLine: "underline" }}
          onPress={() => setLinkPresses((count) => count + 1)}
        >
          link
        </Text>
        {linkPresses > 0 ? ` (pressed ${counted(linkPresses, "time")})` : null}.
      </Text>
      <Text style={styles.caption}>
        {'fontVariant: ["tabular-nums"] gives every digit one width'}
      </Text>
      <View style={[styles.wrappingRow, { gap: 16 }]}>
        <View style={{ alignItems: "flex-end" }}>
          <Text style={styles.caption}>proportional</Text>
          {FIGURES.map((figure) => (
            <Text key={figure} style={styles.body}>
              {figure}
            </Text>
          ))}
        </View>
        <View style={{ alignItems: "flex-end" }}>
          <Text style={styles.caption}>tabular</Text>
          {FIGURES.map((figure) => (
            <Text key={figure} style={[styles.body, TABULAR]}>
              {figure}
            </Text>
          ))}
        </View>
        <TextInput
          defaultValue={FIGURES[0]}
          accessibilityLabel="Tabular amount"
          style={[styles.field, TABULAR, { width: 90 }]}
          focusStyle={styles.fieldFocus}
        />
      </View>
    </Card>
  );
}
