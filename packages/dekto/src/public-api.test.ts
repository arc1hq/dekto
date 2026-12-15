import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { expect, test } from "vitest";

/** Components, hooks and host APIs an app calls. */
const VALUES = [
  "ActivityIndicator",
  "Alert",
  "Appearance",
  "AsyncStorage",
  "Button",
  "Checkbox",
  "Clipboard",
  "ComboBox",
  "createRoot",
  "DateCalendar",
  "DatePicker",
  "dateToISO",
  "Dialogs",
  "Dimensions",
  "DisclosureGroup",
  "Files",
  "getLocale",
  "Image",
  "isDektoError",
  "isoToDate",
  "Linking",
  "List",
  "Menu",
  "Modal",
  "NativeModules",
  "Notifications",
  "OutlineList",
  "Picker",
  "Popover",
  "Pressable",
  "ProgressBar",
  "RadioGroup",
  "render",
  "ScrollView",
  "SearchField",
  "SectionList",
  "SegmentedControl",
  "Sheet",
  "Slider",
  "SplitView",
  "StatusItem",
  "Stepper",
  "Storage",
  "StyleSheet",
  "Switch",
  "Table",
  "TableText",
  "Tabs",
  "Text",
  "TextInput",
  "Toolbar",
  "ToolbarItem",
  "ToolbarSpacer",
  "Updates",
  "useColorScheme",
  "useAsyncStorage",
  "useDialogs",
  "useIsKeyWindow",
  "useLocale",
  "useMenuBar",
  "useNotificationResponse",
  "useQuitRequest",
  "useTitlebar",
  "useUpdateStatus",
  "useWindowDimensions",
  "useWindowTitle",
  "View",
  "Window",
];

/** Prop, handle, payload and error types the package itself declares. */
const TYPES = [
  "AccessibilityProps",
  "ActivityIndicatorProps",
  "AlertButton",
  "AlertOptions",
  "AlertResult",
  "AlertServiceErrorCode",
  "AppearanceChange",
  "ButtonProps",
  "CheckboxProps",
  "ColorPair",
  "ColorSchemeName",
  "ColorValue",
  "ComboBoxProps",
  "ContextMenuRequestEvent",
  "DateCalendarProps",
  "DatePickerProps",
  "DektoError",
  "Dimension",
  "DimensionsChange",
  "DisclosureGroupProps",
  "DroppedFile",
  "DroppedFileHandle",
  "EnvironmentErrorCode",
  "EnvironmentSubscription",
  "FileDropEvent",
  "FileHandle",
  "FileListing",
  "HostApiErrorCode",
  "ImageProps",
  "ItemSeparatorProps",
  "LayoutEvent",
  "ListHandle",
  "ListProps",
  "ListRenderItemInfo",
  "ListSelection",
  "ListSelectionProps",
  "MenuAlign",
  "MenuBarItem",
  "MenuBarSpec",
  "MenuItemProps",
  "MenuPlacement",
  "MenuPoint",
  "MenuProps",
  "MenuSeparatorProps",
  "MenuSide",
  "ModalProps",
  "NativeFunctionType",
  "NativeModule",
  "NativeModuleError",
  "NativeModuleFor",
  "NativeModuleInfo",
  "NativeModuleType",
  "NativeModuleTypes",
  "NativeValue",
  "NotificationContent",
  "NotificationError",
  "NotificationPermission",
  "NotificationResponse",
  "MultilineTextInputProps",
  "OpenOptions",
  "OutlineListProps",
  "PickedFile",
  "PickerItemProps",
  "PickerProps",
  "PopoverProps",
  "PressableProps",
  "ProgressBarProps",
  "QuitRequestHandler",
  "RadioGroupItemProps",
  "RadioGroupProps",
  "RunningPackage",
  "SaveOptions",
  "SaveTarget",
  "ScaledSize",
  "ScrollViewHandle",
  "ScrollViewProps",
  "SearchFieldProps",
  "Section",
  "SectionItemInfo",
  "SectionListHandle",
  "SectionListProps",
  "SectionListRenderItemInfo",
  "SectionSeparatorProps",
  "SegmentedControlChangeEvent",
  "SegmentedControlProps",
  "SegmentedControlSegment",
  "SheetProps",
  "SingleLineTextInputProps",
  "SliderProps",
  "SortDescriptor",
  "SplitPaneState",
  "SplitViewHandle",
  "SplitViewPaneProps",
  "SplitViewProps",
  "StatusItemIcon",
  "StatusItemProps",
  "StatusMenuItem",
  "StatusMenuRole",
  "StepperProps",
  "StorageError",
  "StyleInput",
  "SwitchProps",
  "SystemColor",
  "TableCellInfo",
  "TableColumn",
  "TableHandle",
  "TableProps",
  "TableTextProps",
  "TabsItem",
  "TabsProps",
  "TextInputProps",
  "TextProps",
  "TextStyle",
  "ToolbarItemProps",
  "ToolbarProps",
  "ToolbarSpacerProps",
  "ToolbarVisibilityPriority",
  "TypedNativeModule",
  "UpdateCheck",
  "UpdateStatus",
  "ViewHandle",
  "ViewProps",
  "ViewStyle",
  "WindowProps",
];

/**
 * The only `protocol.ts` names an app sees: each appears in a public prop, event
 * payload or hook result. Ops, batches, node props, events and limits stay internal.
 */
const WIRE_TYPES = [
  "AccessibilityRole",
  "AccessibilityState",
  "AccessibilityValue",
  "ChangeTextEvent",
  "FocusGroup",
  "ImageErrorCode",
  "ImageErrorEvent",
  "ImageLoadEvent",
  "ImageSource",
  "KeyEvent",
  "KeyUpEvent",
  "LayerAnimation",
  "Locale",
  "MenuRole",
  "Modifiers",
  "ResizeMode",
  "TextRange",
  "TextSelection",
  "Titlebar",
  "TransitionEasing",
];

interface EntryExport {
  readonly name: string;
  readonly kind: "value" | "type";
  /** File name of the module that declares it, such as `protocol.ts`. */
  readonly module: string;
}

/** Every name `index.ts` exports, resolved through re-exports by the type checker. */
function entryExports(): EntryExport[] {
  const configPath = fileURLToPath(
    new URL("../tsconfig.json", import.meta.url),
  );
  const config = ts.getParsedCommandLineOfConfigFile(configPath, undefined, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic(diagnostic) {
      throw new Error(
        ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"),
      );
    },
  });
  if (config === undefined) throw new Error(`cannot read ${configPath}`);
  const entry = fileURLToPath(new URL("./index.ts", import.meta.url));
  const program = ts.createProgram([entry], config.options);
  const checker = program.getTypeChecker();
  const source = program.getSourceFile(entry);
  const module = source && checker.getSymbolAtLocation(source);
  if (module === undefined) throw new Error(`${entry} is not a module`);
  return checker.getExportsOfModule(module).map((exported) => {
    const target =
      exported.flags & ts.SymbolFlags.Alias
        ? checker.getAliasedSymbol(exported)
        : exported;
    const declaration = target.declarations?.[0];
    if (declaration === undefined)
      throw new Error(`${exported.name} has no declaration`);
    return {
      name: exported.name,
      kind: target.flags & ts.SymbolFlags.Value ? "value" : "type",
      module: basename(declaration.getSourceFile().fileName),
    };
  });
}

const sorted = (names: readonly string[]) =>
  [...names].sort((left, right) => left.localeCompare(right));

test("the package entry exports exactly the app API", () => {
  const exported = entryExports();
  const names = (kind: EntryExport["kind"]) =>
    sorted(
      exported
        .filter((entry) => entry.kind === kind)
        .map((entry) => entry.name),
    );
  expect(names("value")).toEqual(sorted(VALUES));
  expect(names("type")).toEqual(sorted([...TYPES, ...WIRE_TYPES]));
  expect(
    sorted(
      exported
        .filter((entry) => entry.module === "protocol.ts")
        .map((entry) => entry.name),
    ),
  ).toEqual(sorted(WIRE_TYPES));
});
