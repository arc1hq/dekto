import { Text, TextInput, View } from "@dekto/core";
import type { ReactNode } from "react";
import { accents, Card, useStyles } from "../kit.js";

/**
 * The folders under `examples/gallery/assets/fonts/`. Inter has one upright face at
 * weight 400 and FiraMono one at 500. Broken's only face is a 12-byte file that starts
 * like a TrueType font, so `dekto build` ships it, the runner refuses it with a warning,
 * and the family draws in the system font.
 */
type GalleryFamily = "Broken" | "FiraMono" | "Inter";

/**
 * The families this run declares. An app never needs this: it always runs beside its
 * own `assets/`. The gallery's bundle also runs without them (`pnpm gallery` starts
 * `dist/gallery.js`, and some tests give it no fonts), and a style that names an
 * undeclared family throws, so each specimen checks the startup list first. No public
 * `@dekto/core` API lists the declared families; this reads the host's startup message.
 */
const declared: ReadonlySet<string> = new Set(
  globalThis.__dekto?.startup.fonts ?? [],
);

const WEIGHTS = ["normal", "medium", "semibold", "bold"] as const;

/** Figures whose proportional widths differ most, as the Text card's. */
const FIGURES = ["1111.11", "8888.88"] as const;

/** One string in every family, so their widths compare on screen. */
const SAMPLE = "Hamburgefonstiv 0123456789";

/** `children` when `family` is declared, else a line that says it is not. */
function IfDeclared(props: {
  family: GalleryFamily;
  children: ReactNode;
}): ReactNode {
  const styles = useStyles();
  if (declared.has(props.family)) return props.children;
  return (
    <Text style={styles.note}>
      {`${props.family} is not declared in this run; start the gallery with pnpm dev:gallery to load assets/fonts`}
    </Text>
  );
}

/** `SAMPLE` in `family` beside its name; the system font's when `family` is absent. */
function Sample(props: { family?: GalleryFamily }): ReactNode {
  const styles = useStyles();
  const family = props.family;
  const line = (
    <View style={styles.row}>
      <Text style={[styles.caption, { width: 64 }]}>{family ?? "system"}</Text>
      <Text
        style={
          family === undefined
            ? styles.body
            : [styles.body, { fontFamily: family }]
        }
      >
        {SAMPLE}
      </Text>
    </View>
  );
  return family === undefined ? (
    line
  ) : (
    <IfDeclared family={family}>{line}</IfDeclared>
  );
}

/** One line per weight, then italic: every request draws one of the family's faces. */
function Specimen(props: { family: GalleryFamily; faces: string }): ReactNode {
  const styles = useStyles();
  return (
    <IfDeclared family={props.family}>
      <Text style={styles.caption}>{`${props.family}: ${props.faces}`}</Text>
      <View style={styles.wrappingRow}>
        {WEIGHTS.map((fontWeight) => (
          <Text
            key={fontWeight}
            style={[styles.body, { fontFamily: props.family, fontWeight }]}
          >
            {fontWeight}
          </Text>
        ))}
        <Text
          style={[
            styles.body,
            { fontFamily: props.family, fontStyle: "italic" },
          ]}
        >
          italic
        </Text>
      </View>
    </IfDeclared>
  );
}

export function FontsSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={46} title="Fonts" accent={accents.text}>
      <Text style={styles.caption}>
        Each folder in assets/fonts/ declares a family; fontFamily names it.
        Broken's only face fails to load, so it draws as system.
      </Text>
      <Sample />
      <Sample family="Inter" />
      <Sample family="FiraMono" />
      <Sample family="Broken" />
      <Specimen
        family="Inter"
        faces="one face, Regular 400: no bold or italic is synthesized"
      />
      <Specimen
        family="FiraMono"
        faces="one face, Medium 500: every weight draws it"
      />
      <IfDeclared family="Inter">
        <IfDeclared family="FiraMono">
          <Text style={styles.caption}>Hover the span: it switches family</Text>
          <Text style={[styles.body, { fontFamily: "Inter" }]}>
            {"Inter around a "}
            <Text
              style={{ color: "#0c8599" }}
              hoverStyle={{ fontFamily: "FiraMono" }}
            >
              span that turns FiraMono
            </Text>
            {" on hover, and back."}
          </Text>
        </IfDeclared>
        <Text style={styles.caption}>
          {'Inter digits, then fontVariant: ["tabular-nums"]'}
        </Text>
        <View style={[styles.wrappingRow, { gap: 16 }]}>
          {[false, true].map((tabular) => (
            <View key={String(tabular)} style={{ alignItems: "flex-end" }}>
              {FIGURES.map((figure) => (
                <Text
                  key={figure}
                  style={[
                    styles.body,
                    {
                      fontFamily: "Inter",
                      fontVariant: tabular ? ["tabular-nums"] : [],
                    },
                  ]}
                >
                  {figure}
                </Text>
              ))}
            </View>
          ))}
        </View>
        <TextInput
          defaultValue="Typed in Inter"
          accessibilityLabel="Inter field"
          style={[styles.field, { fontFamily: "Inter" }]}
          focusStyle={styles.fieldFocus}
        />
      </IfDeclared>
    </Card>
  );
}
