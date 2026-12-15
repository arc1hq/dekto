import { expect, test } from "vitest";
import { serverSentEvents } from "./sse.js";

/** The events a body gives when it arrives in these chunks. */
async function eventsOf(chunks: readonly Uint8Array[]): Promise<string[]> {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(chunk);
      controller.close();
    },
  });
  const events: string[] = [];
  for await (const data of serverSentEvents(new Response(body)))
    events.push(data);
  return events;
}

const bytes = (text: string) => new TextEncoder().encode(text);

test("the data of each event is given, wherever the body is cut", async () => {
  const body = bytes('event: a\ndata: {"text":"né 😀"}\n\ndata: two\n\n');
  const expected = ['{"text":"né 😀"}', "two"];
  expect(await eventsOf([body])).toEqual(expected);
  for (let cut = 1; cut < body.length; cut++)
    expect(await eventsOf([body.slice(0, cut), body.slice(cut)])).toEqual(
      expected,
    );
  expect(
    await eventsOf(Array.from(body, (byte) => Uint8Array.of(byte))),
  ).toEqual(expected);
});

test("lines may end in CRLF, and the cut may fall between CR and LF", async () => {
  expect(
    await eventsOf([bytes("data: one\r"), bytes("\n\r"), bytes("\n")]),
  ).toEqual(["one"]);
});

test("several data lines are one event, and one space after the colon is dropped", async () => {
  expect(await eventsOf([bytes("data: one\ndata:  two\ndata:\n\n")])).toEqual([
    "one\n two\n",
  ]);
});

test("comments, other fields and an event cut off by the end give nothing", async () => {
  expect(
    await eventsOf([
      bytes(": hello\n\nid: 1\nretry: 5\nevent: ping\n\ndata: cut off\n"),
    ]),
  ).toEqual([]);
  expect(await eventsOf([])).toEqual([]);
});
