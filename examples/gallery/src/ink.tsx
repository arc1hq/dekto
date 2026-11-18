import { StyleSheet } from "tansy";

/**
 * The gallery paints its own light page and cards in both appearances. Since protocol
 * v51, Text without a colour follows the system label colour, near-white in Dark, so
 * gallery text on those surfaces pins the opaque black that was the default before
 * v51. Sheet content keeps its own appearance-aware colours.
 */
export const pinnedInk = StyleSheet.create({ ink: { color: "#000000" } }).ink;
