import type { Section, SectionListProps } from "./index.js";

const valid: Section<string> = { key: "one", data: ["a"] };
// @ts-expect-error: section keys are mandatory, never inferred from positions.
const missingKey: Section<string> = { data: ["a"] };
const props: SectionListProps<string> = {
  sections: [valid],
  keyExtractor: (item) => item,
  renderItem: ({ item, index, section }) => item + index + section.key,
  estimatedItemExtent: 20,
};
// @ts-expect-error: sizing modes are exclusive.
const both: SectionListProps<string> = { ...props, itemExtent: 30 };
void [missingKey, both];
