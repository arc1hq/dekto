/**
 * The data of each Server-Sent Event of `response`, as it arrives. Chunks may end anywhere,
 * in the middle of a character too. Comments, the fields `event`, `id` and `retry`, and an
 * event that the body's end cuts off are left out.
 */
export async function* serverSentEvents(
  response: Response,
): AsyncGenerator<string, void> {
  const decoder = new TextDecoder();
  let rest = "";
  let data: string[] = [];
  for await (const chunk of response.body ?? []) {
    const lines = (rest + decoder.decode(chunk, { stream: true })).split("\n");
    rest = lines.pop() ?? "";
    for (const ended of lines) {
      const line = ended.endsWith("\r") ? ended.slice(0, -1) : ended;
      if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
      if (line !== "") continue;
      if (data.length > 0) yield data.join("\n");
      data = [];
    }
  }
}
