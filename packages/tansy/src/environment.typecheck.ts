import {
  Appearance,
  type ColorSchemeName,
  Dimensions,
  type ScaledSize,
  useColorScheme,
  useWindowDimensions,
} from "./index.js";

export function useReaders(): [ColorSchemeName, ScaledSize, number] {
  const scheme: ColorSchemeName = useColorScheme();
  const size: ScaledSize = useWindowDimensions();
  // @ts-expect-error: dimensions objects are read-only snapshots.
  size.width = 1;
  // @ts-expect-error: v1 supports only the window, never the screen.
  Dimensions.get("screen");
  // @ts-expect-error: the only event is "change".
  Dimensions.addEventListener("resize", () => {});
  const subscription = Appearance.addChangeListener(({ colorScheme }) => {
    // @ts-expect-error: the scheme may be null when the backend cannot tell.
    const known: "light" | "dark" = colorScheme;
    return known;
  });
  subscription.remove();
  return [scheme, Dimensions.get("window"), size.fontScale];
}
