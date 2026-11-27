import type { ReactNode } from "react";
import { Text, View } from "tansy";
import { accents, Card, darkStyles, lifted, useStyles } from "../kit.js";

export function TextSection(): ReactNode {
  const styles = useStyles();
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
        <Text
          style={{
            fontWeight: "bold",
            color: styles === darkStyles ? lifted("#1971c2") : "#1971c2",
          }}
        >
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
    </Card>
  );
}
