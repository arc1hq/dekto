import { existsSync, readdirSync } from "node:fs";
import { relative } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { expect, test } from "vitest";

// Which text fields of the examples draw the Mac's text-field frame (HUE-1). It is read
// from the source with the type checker, because half of the fields mount only once a
// sheet, a popover or a settings page is open.

const root = fileURLToPath(new URL("../../", import.meta.url));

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

/** `answer: file label` for every `<TextInput>` of the app in folder `name`. */
function fields(name: string): string[] {
  const config = ts.getParsedCommandLineOfConfigFile(
    `${root}${name}/tsconfig.json`,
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
    const file = relative(root, source.fileName);
    if (!file.startsWith(`${name}/`) || /node_modules|\.test\./.test(file))
      continue;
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

test("every TextInput of the examples and the test bench, with whether native frames it", () => {
  const apps = [
    ...readdirSync(`${root}examples`).map((name) => `examples/${name}`),
    "testbench",
  ].filter((name) => existsSync(`${root}${name}/tsconfig.json`));
  // The chat and the gallery leave every field to native. The test bench's have boxes of
  // their own, but for the one that shows the frame.
  expect(apps.flatMap(fields)).toEqual([
    'framed: examples/chat/src/composer.tsx "Message"',
    'framed: examples/chat/src/rename.tsx "Name"',
    'framed: examples/chat/src/settings.tsx "API key"',
    'framed: examples/chat/src/settings.tsx "Address"',
    'framed: examples/chat/src/settings.tsx "Model"',
    'framed: examples/gallery/src/topics/fields.tsx "About you"',
    'framed: examples/gallery/src/topics/fields.tsx "Email"',
    'framed: examples/gallery/src/topics/fields.tsx "Full name"',
    'framed: examples/gallery/src/topics/fields.tsx "Password"',
    'framed: examples/gallery/src/topics/menus-and-popovers.tsx "Album name"',
    'framed: examples/gallery/src/topics/sheets-and-alerts.tsx "Playlist name"',
    'framed: examples/gallery/src/topics/tabs-and-disclosure.tsx "Your name"',
    'framed: examples/gallery/src/topics/windows-and-toolbars.tsx "Note"',
    'own box: examples/native/src/app.tsx "Name"',
    'framed: testbench/src/cards/looks.tsx "Framed field"',
    'own box: testbench/src/cards/disclosure.tsx "Disclosure draft"',
    'own box: testbench/src/cards/fonts.tsx "Inter field"',
    'own box: testbench/src/cards/multiline.tsx "Disabled field"',
    'own box: testbench/src/cards/multiline.tsx "Message"',
    'own box: testbench/src/cards/multiline.tsx "Notes"',
    'own box: testbench/src/cards/multiline.tsx "Read-only field"',
    'own box: testbench/src/cards/network.tsx "Fetch URL"',
    'own box: testbench/src/cards/password.tsx "API key"',
    'own box: testbench/src/cards/popover.tsx "Name"',
    'own box: testbench/src/cards/refs.tsx "Field with autoFocus"',
    "own box: testbench/src/cards/section-list.tsx {`Filter section …`}",
    'own box: testbench/src/cards/sheet.tsx "Document name"',
    'own box: testbench/src/cards/stepper.tsx "Minutes field"',
    'own box: testbench/src/cards/tabs.tsx "Tabs draft"',
    'own box: testbench/src/cards/text.tsx "Tabular amount"',
    'own box: testbench/src/cards/unsaved-changes.tsx "Letter"',
    'own box: testbench/src/cards/web-socket.tsx "WebSocket address"',
    'own box: testbench/src/cards/web-socket.tsx "WebSocket message"',
    "own box: testbench/src/cards/windows.tsx {`… text`}",
  ]);
}, 60_000);
