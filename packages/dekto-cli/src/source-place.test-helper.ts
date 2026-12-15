/** Where `token` is in `text`, which has it exactly once. Counts from 1, in UTF-16 units. */
export function placeOf(token: string, text: string) {
  const start = text.indexOf(token);
  if (start === -1 || text.includes(token, start + 1))
    throw new Error(`not exactly one ${token}`);
  const before = text.slice(0, start).split("\n");
  return { line: before.length, column: (before.at(-1)?.length ?? 0) + 1 };
}
