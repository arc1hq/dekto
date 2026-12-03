import { expect, test } from "vitest";
import {
  MAX_BATCH_LIST_METADATA_ENTRIES,
  MAX_LIST_METADATA_ENTRIES,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { list, rowMetadata } from "./protocol.schema.js";
import { isBatch } from "./validate.js";

test("metadata rejects nonfinite indices, explicit undefined and oversized arrays", () => {
  for (const index of [NaN, Infinity, -Infinity])
    expect(rowMetadata.safeParse([{ index, kind: "header" }]).success).toBe(
      false,
    );
  expect(
    rowMetadata.safeParse([{ index: 0, kind: "header", sticky: undefined }])
      .success,
  ).toBe(false);
  expect(
    list.safeParse({
      axis: "vertical",
      item_extent: 20,
      row_metadata: undefined,
    }).success,
  ).toBe(false);
  const entries = Array.from(
    { length: MAX_LIST_METADATA_ENTRIES + 1 },
    (_, index) => ({ index, kind: "header" }),
  );
  expect(rowMetadata.safeParse(entries).success).toBe(false);
});

test("batch budget includes full tables across repeated replacements", () => {
  const row_metadata = Array.from(
    { length: MAX_LIST_METADATA_ENTRIES },
    (_, index) => ({ index, kind: "header" }),
  );
  const operation = {
    op: "patch",
    id: 65536,
    props: {
      list: { set: { axis: "vertical", item_extent: 20, row_metadata } },
    },
  };
  const full = MAX_BATCH_LIST_METADATA_ENTRIES / MAX_LIST_METADATA_ENTRIES;
  expect(
    isBatch({ version: PROTOCOL_VERSION, ops: Array(full).fill(operation) }),
  ).toBe(true);
  expect(
    isBatch({
      version: PROTOCOL_VERSION,
      ops: Array(full + 1).fill(operation),
    }),
  ).toBe(false);
});
