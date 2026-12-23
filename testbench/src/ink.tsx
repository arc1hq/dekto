import { StyleSheet } from "@dekto/core";

/**
 * Since protocol v51, Text without a colour follows the system label colour, near-white
 * in Dark. The gallery's page, cards, fields and dialogs follow the appearance, so their
 * text sets no colour. Text on a chip that keeps its light fill in both appearances
 * pins the opaque black that was the default before v51.
 */
export const pinnedInk = StyleSheet.create({ ink: { color: "#000000" } }).ink;
