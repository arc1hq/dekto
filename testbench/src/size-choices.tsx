import { Picker } from "@dekto/core";

// Module-level items keep every Picker's children stable across renders, so a
// selection does not rebuild them (250 for the country picker) and each Picker
// sees the same children it parsed last time.
export const sizeChoices = [
  <Picker.Item key="small" label="Small" value="Small" />,
  <Picker.Item key="medium" label="Medium" value="Medium" />,
  <Picker.Item key="large" label="Large" value="Large" enabled={false} />,
];
