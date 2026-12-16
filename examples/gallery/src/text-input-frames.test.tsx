import { existsSync, readdirSync } from "node:fs";
import { relative } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { expect, test } from "vitest";

// Which text fields of the examples draw the Mac's text-field frame (HUE-1). It is read
// from the source with the type checker, because half of the fields mount only once a
// sheet, a popover or a settings page is open.

const examples = fileURLToPath(new URL("../../", import.meta.url));

/** The style keys of which any one takes the frame off, with their per-side forms. */
const OWN_BOX =
  /^(backgroundColor|border(Top|Right|Bottom|Left|Start|End)?(Width|Color)|border(Top|Bottom)?(Left|Right|Start|End)?Radius)$/;

/** Whether the `style` expression sets an own box at every render. */
function ownBox(checker: ts.TypeChecker, style: ts.Expression): boolean {
  if (ts.isArrayLiteralExpression(style))
    return style.elements.some((part) => ownBox(checker, part));
  if (ts.isConditionalExpression(style))
    return ownBox(checker, style.whenTrue) && ownBox(checker, style.whenFalse);
  return checker
    .getTypeAtLocation(style)
    .getProperties()
    .some(
      (key) =>
        OWN_BOX.test(key.name) && (key.flags & ts.SymbolFlags.Optional) === 0,
    );
}

/** `answer: file label` for every `<TextInput>` of the example app `name`. */
function fields(name: string): string[] {
  const config = ts.getParsedCommandLineOfConfigFile(
    `${examples}${name}/tsconfig.json`,
    {},
    {
      ...ts.sys,
      onUnRecoverableConfigFileDiagnostic(diagnostic) {
        throw new Error(
          ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"),
        );
      },
    },
  );
  if (config === undefined) throw new Error(`No tsconfig for ${name}`);
  const program = ts.createProgram(config.fileNames, config.options);
  const checker = program.getTypeChecker();
  const found: string[] = [];
  for (const source of program.getSourceFiles()) {
    const file = relative(examples, source.fileName);
    if (file.startsWith("..") || /node_modules|\.test\./.test(file)) continue;
    const visit = (node: ts.Node) => {
      ts.forEachChild(node, visit);
      if (
        !(ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) ||
        node.tagName.getText(source) !== "TextInput"
      )
        return;
      const attribute = (key: string) =>
        node.attributes.properties.find(
          (property): property is ts.JsxAttribute =>
            ts.isJsxAttribute(property) &&
            property.name.getText(source) === key,
        )?.initializer;
      const style = attribute("style");
      const own =
        style !== undefined &&
        ts.isJsxExpression(style) &&
        style.expression !== undefined &&
        ownBox(checker, style.expression);
      const label = attribute("accessibilityLabel")
        ?.getText(source)
        .replace(/\$\{[^}]*\}/g, "…");
      found.push(`${own ? "own box" : "framed"}: ${file} ${label}`);
    };
    visit(source);
  }
  return found.sort();
}

test("every TextInput of the examples, with whether native frames it", () => {
  const apps = readdirSync(examples).filter((name) =>
    existsSync(`${examples}${name}/tsconfig.json`),
  );
  // The chat leaves every field to native. The gallery's have boxes of their own, but for
  // the one that shows the frame.
  expect(apps.flatMap(fields)).toEqual([
    'framed: chat/src/composer.tsx "Message"',
    'framed: chat/src/rename.tsx "Name"',
    'framed: chat/src/settings.tsx "API key"',
    'framed: chat/src/settings.tsx "Address"',
    'framed: chat/src/settings.tsx "Model"',
    'framed: gallery/src/cards/looks.tsx "Framed field"',
    'own box: gallery/src/cards/disclosure.tsx "Disclosure draft"',
    'own box: gallery/src/cards/fonts.tsx "Inter field"',
    'own box: gallery/src/cards/multiline.tsx "Disabled field"',
    'own box: gallery/src/cards/multiline.tsx "Message"',
    'own box: gallery/src/cards/multiline.tsx "Notes"',
    'own box: gallery/src/cards/multiline.tsx "Read-only field"',
    'own box: gallery/src/cards/network.tsx "Fetch URL"',
    'own box: gallery/src/cards/password.tsx "API key"',
    'own box: gallery/src/cards/popover.tsx "Name"',
    'own box: gallery/src/cards/refs.tsx "Field with autoFocus"',
    "own box: gallery/src/cards/section-list.tsx {`Filter section …`}",
    'own box: gallery/src/cards/sheet.tsx "Document name"',
    'own box: gallery/src/cards/stepper.tsx "Minutes field"',
    'own box: gallery/src/cards/tabs.tsx "Tabs draft"',
    'own box: gallery/src/cards/text.tsx "Tabular amount"',
    'own box: gallery/src/cards/unsaved-changes.tsx "Letter"',
    'own box: gallery/src/cards/web-socket.tsx "WebSocket address"',
    'own box: gallery/src/cards/web-socket.tsx "WebSocket message"',
    "own box: gallery/src/cards/windows.tsx {`… text`}",
    'own box: native/src/app.tsx "Name"',
  ]);
}, 60_000);
