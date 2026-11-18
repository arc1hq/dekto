import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { bundle, hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import type { Batch } from "./protocol.js";
import { PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { inactiveOverlay } from "./shadow-tree.js";
import { enUSLocale } from "./locale.test-helper.js";

const source = `import React, {useState, Suspense, StrictMode, Activity} from 'react';
import {createRoot, View, Text, ScrollView, Pressable, List, TextInput, Image} from './src/index.ts';
import Reconciler from 'react-reconciler';
import {ConcurrentRoot} from 'react-reconciler/constants.js';
import {createHostConfig} from './src/host-config.ts';
import {createEmitter} from './src/op-emitter.ts';
let windowRuntime;
function windowRenderer(){
 if(windowRuntime) return windowRuntime;
 const emitter=createEmitter(globalThis.__tansy,error=>{throw error},()=>false);
 const reconciler=Reconciler(createHostConfig(emitter,{current:0}));
 const container={type:'Root',id:0,first:null,last:null};
 const fail=error=>{throw error};
 const root=reconciler.createContainer(container,ConcurrentRoot,null,false,null,'',fail,fail,fail,null);
 return windowRuntime={emitter,reconciler,root};
}
function StatefulRow({item,index}) { const [count,setCount]=useState(0); if(item.label === "blocked") throw pending; return h(View,{onPress:()=>setCount(count+1)},h(Text,null,item.label ?? item,':'+count+':'+index)); }
const root = createRoot(0);
const h = React.createElement;
class Boundary extends React.Component { state = {failed:false}; static getDerivedStateFromError(){return {failed:true}} render(){return this.state.failed ? h(Text,null,'error') : this.props.children} }
function Throw(){throw Error('render failure')}
let ready = false; const pending = new Promise(()=>{});
function Suspend(){if(!ready) throw pending; return h(Text,null,'ready')}
let queueEditorText;
function Editor({submitted}){
 const [text,setText]=useState('initial');
 queueEditorText=setText;
 return h(View,null,h(TextInput,{onChangeText:setText,onSubmit:()=>submitted(text)}),h(Text,null,text));
}
let setParentValue;
function Controlled({policy,initial,extra,record}){
 const [value,setValue]=useState(initial);
 setParentValue=setValue;
 const onChangeText=policy==='none'?undefined:(text,metadata)=>{record(text,metadata.revision); if(policy==='accept') setValue(text); else if(policy==='upper') setValue(text.toUpperCase()); else if(policy==='filter') setValue(text.replace(/[0-9]/g,''));};
 return h(View,null,h(TextInput,{value,onChangeText,...extra}),h(Text,null,'='+value));
}
function Counter(){const [count,setCount]=useState(0); return h(View,{onPress:()=>setCount(count+1)},h(Text,null,count))}
globalThis.api={
 dndView(props){root.render(h(View,props))},
 dndList(data, options={}){root.render(h(List,{data,keyExtractor:String,itemExtent:20,renderItem:({item})=>h(Text,null,item),...options}))},
 dndHiddenList(data, options={}){root.render(h(List,{data,keyExtractor:String,itemExtent:20,renderItem:({item})=>h(View,{hidden:item.startsWith('hidden')},h(Text,null,item)),...options}))},
 textLines(props){root.render(h(Text,props,h(Text,{numberOfLines:2,ellipsizeMode:"head"},"span")))},
 selectable(value){root.render(h(Text,{selectable:value},h(Text,{selectable:true},"span")))},
 windowList(values,options={}){const {reconciler,root}=windowRenderer(); reconciler.updateContainer(h(List,{data:values,itemExtent:40,keyExtractor:item=>item.id ?? item,renderItem:info=>h(StatefulRow,info),windowed:true,...options}),root,null,null)},
 sessionList(values,options={},wrap={}){root.render(h(View,{hidden:wrap.hidden ?? false},h(Text,null,wrap.label ?? 'label'),h(Activity,{mode:wrap.mode ?? 'visible'},h(List,{data:values,itemExtent:40,keyExtractor:item=>item.id ?? item,renderItem:info=>h(StatefulRow,info),windowed:true,...options}))))},
 listRange(request){for(const node of windowRenderer().emitter.live.values()) if(node.type==='View' && node.props.onListRange) node.props.onListRange(request)},
 rowPress(){for(const node of windowRenderer().emitter.live.values()) if(node.type==='View' && node.props.onPress) {node.props.onPress();break}},
 scrollAccessibility(props){root.render(h(ScrollView,props,h(Text,null,"content")))},
 rowAccessibility(label){root.render(h(List,{data:["a","b"],keyExtractor:String,itemExtent:40,getItemAccessibility:(item,index)=>({accessibilityRole:"button",accessibilityLabel:label+item,accessibilityState:{selected:index===0}}),renderItem:({item})=>h(Text,null,item)}))},
 image(props){root.render(h(Image,props))},
 input(props){root.render(h(TextInput,props))},
 inputTree(props,hidden=false,mode='visible'){root.render(h(View,{hidden},h(Activity,{mode},h(TextInput,props))))},
 editor(submitted){root.render(h(Editor,{submitted}))},
 controlled(policy,initial,extra={},record=()=>{}){root.render(h(Controlled,{policy,initial,extra,record}))},
 setParentValue(value){setParentValue(value)},
 queueEditorText(text){queueEditorText(text)},
 virtualList(values,extent=40,decorated=false,estimated=false){root.render(h(List,{data:values,...(estimated?{estimatedItemExtent:extent}:{itemExtent:extent}),...(decorated?{overscan:0}:{}),keyExtractor:String,renderItem:({item})=>decorated?h(View,{hidden:item==='3',accessibilityElementsHidden:item==='4',focusable:Number(item)%2===0,accessibilityLabel:'Declared row '+item,onPress:()=>{},onFocus:()=>{},onBlur:()=>{},focusStyle:{backgroundColor:'#ffaaaa'},style:{height:36,justifyContent:'center'}},h(Text,null,'List text '+item)):h(Text,null,item)}))},
 show(value){root.render(value)}, second(){createRoot(1).render(h(Text,null,'second window'))}, unmount(){root.unmount()},
 text(value){root.render(h(Text,null,value))},
 list(values){root.render(h(View,null,values.map(value=>h(Text,{key:value},value))))},
 props(style,handler){root.render(h(View,{style,onPress:handler}))},
 nested(){root.render(h(Text,null,'a',h(Text,null,'b'),'c'))},
 fragment(){root.render(h(React.Fragment,null,h(Text,null,'a'),h(Text,null,'b')))},
 error(){root.render(h(Boundary,null,h(Throw)))},
 suspense(){root.render(h(Suspense,{fallback:h(Text,null,'loading')},h(View,null,h(Text,null,'discarded render'),h(Suspend))))},
 reveal(){ready=true;this.suspense()}, resuspend(){ready=false;this.suspense()},
 strict(){root.render(h(StrictMode,null,h(Counter)))},
 counter(){root.render(h(Counter))},
 rawActivity(mode,value){root.render(h(Text,null,h(Activity,{mode},value)))},
 hiddenProp(hidden){root.render(h(View,{hidden},h(Text,null,'retained')))},
 activity(mode){root.render(h(View,null,h(Text,null,'before'),h(Activity,{mode},h(Text,null,'retained'),h(Text,null,'second')),h(Text,null,'after')))},
 invalid(){root.render(h(Boundary,null,h(View,null,'bad')))},
 scroll(horizontal,rows){root.render(h(ScrollView,{horizontal,style:{height:120},contentContainerStyle:{padding:4,gap:2}},rows.map(row=>h(Text,{key:row},row))))},
 hostScroll(scroll){root.render(h('View',{scroll},h(Text,null,'content')))},
 textScroll(){root.render(h(Boundary,null,h('Text',{scroll:'vertical'},'bad')))},
 pressable(props){root.render(h(Pressable,props,h(Text,{style:{cursor:'pointer'},hoverStyle:props.link},'label')))},
 badOverlay(){root.render(h(Boundary,null,h(View,{hoverStyle:{gap:-1}})))},
 accessible(p){root.render(h(View,p.view,h(Text,p.text,'title',h(Text,p.span,'span')),h(Pressable,p.pressable,h(Text,null,'go')),h(TextInput,p.input),h(Image,{source:{bundle:'logo.png'},...p.image})))}
};`;
const compiled = await build({
  stdin: {
    contents: source,
    resolveDir: new URL("..", import.meta.url).pathname,
  },
  bundle: true,
  write: false,
  format: "iife",
  platform: "neutral",
  target: "es2023",
  define: hostDefines(false),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing test bundle");

type API = {
  dndView(props: Record<string, unknown>): void;
  dndList(data: readonly string[], options?: Record<string, unknown>): void;
  dndHiddenList(
    data: readonly string[],
    options?: Record<string, unknown>,
  ): void;
  selectable(value?: boolean): void;
  windowList(
    values: (string | { id: string; label: string })[],
    options?: { windowed?: boolean; initialNumToRender?: number },
  ): void;
  sessionList(
    values: string[],
    options?: {
      windowed?: boolean;
      initialNumToRender?: number;
      hidden?: boolean;
    },
    wrap?: { hidden?: boolean; mode?: "visible" | "hidden"; label?: string },
  ): void;
  listRange(request: import("./shadow-tree.js").ListRangeRequest): void;
  rowPress(): void;
  scrollAccessibility(props: Record<string, unknown>): void;
  rowAccessibility(label: string): void;
  image(props: Record<string, unknown>): void;
  input(props: Record<string, unknown>): void;
  inputTree(
    props: Record<string, unknown>,
    hidden?: boolean,
    mode?: string,
  ): void;
  editor(submitted: (text: string) => void): void;
  controlled(
    policy: "accept" | "reject" | "upper" | "filter" | "none",
    initial: string,
    extra?: Record<string, unknown>,
    record?: (text: string, revision: number) => void,
  ): void;
  setParentValue(value: string): void;
  queueEditorText(text: string): void;
  virtualList(
    values: string[],
    extent?: number,
    decorated?: boolean,
    estimated?: boolean,
  ): void;
  rawActivity(mode: string, value: string): void;
  hiddenProp(hidden: boolean): void;
  second(): void;
  text(value: string): void;
  list(values: string[]): void;
  props(style: unknown, handler?: () => void): void;
  nested(): void;
  fragment(): void;
  error(): void;
  suspense(): void;
  reveal(): void;
  resuspend(): void;
  strict(): void;
  counter(): void;
  activity(mode: string): void;
  unmount(): void;
  invalid(): void;
  scroll(horizontal: boolean, rows: string[]): void;
  hostScroll(scroll: string | undefined): void;
  textScroll(): void;
  pressable(props: Record<string, unknown>): void;
  badOverlay(): void;
  textLines(props: Record<string, unknown>): void;
  accessible(props: Record<string, Record<string, unknown>>): void;
};
function realm(
  code: string,
  options: { version?: number; roots?: number[]; failCommit?: boolean } = {},
) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const caught: unknown[] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let acknowledged = false;
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard" as const, height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: options.version ?? PROTOCOL_VERSION,
      roots: options.roots ?? [0],
    },
    acknowledge(ack) {
      expect(ack.version).toBe(PROTOCOL_VERSION);
      expect(acknowledged).toBe(false);
      acknowledged = true;
    },
    commit(batch) {
      expect(acknowledged).toBe(true);
      // Parsing clones the typed host batch; JSON round-tripping would copy it again.
      // Zod widens optional fields to include undefined, unlike the host's Batch type.
      const snapshot = batchSchema.parse(batch) as Batch;
      if (options.failCommit) throw new Error("decode failure");
      batches.push(snapshot);
    },
    caught(value) {
      caught.push(value);
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  function schedule(callback: () => void) {
    tasks.set(++timer, callback);
    return timer;
  }
  const intrinsics: Record<string, unknown> = runInNewContext(
    'Object.fromEntries(Object.getOwnPropertyNames(globalThis).filter(key => !["Intl"].includes(key)).map(key => [key,globalThis[key]]))',
  );
  const missing = new Set<string>();
  const globals: Record<string, unknown> = {
    ...intrinsics,
    __tansy: host,
    console: {
      log() {},
      info() {},
      warn(...args: unknown[]) {
        warnings.push(args);
      },
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setInterval: schedule,
    clearInterval: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  };
  delete globals.globalThis;
  const proxy = new Proxy(globals, {
    get(target, key, receiver) {
      if (typeof key === "string" && !(key in target)) missing.add(key);
      return Reflect.get(target, key, receiver);
    },
  });
  globals.globalThis = proxy;
  const context = createContext(proxy);
  runInContext(code, context);
  function drain() {
    let count = 0;
    while (tasks.size) {
      if (++count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  const api = globals.api as API;
  return {
    api,
    batches,
    errors,
    caught,
    warnings,
    missing,
    drain,
    event(event: Parameters<Parameters<Host["listen"]>[0]["event"]>[0]) {
      receivers?.event(event);
    },
    press(node: number) {
      receivers?.event({ node, kind: "press", priority: "discrete" });
    },
    fatal() {
      receivers?.fatal({ kind: "decode", message: "failed" });
    },
  };
}
function scenario(
  name: string,
  run: (runtime: ReturnType<typeof realm>) => void,
) {
  test(name, () => {
    const runtime = realm(script);
    run(runtime);
    const golden = { scenario: name, roots: [0], batches: runtime.batches };
    const path = new URL(
      `../../../fixtures/reconciler/${name}.json`,
      import.meta.url,
    );
    if (process.env.TANSY_UPDATE_GOLDENS === "1")
      writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
    expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  });
}
scenario("image", (runtime) => {
  const calls: unknown[] = [];
  const handlers = {
    onLoadStart: () => calls.push("start"),
    onLoad: (event: unknown) => calls.push(event),
    onError: (event: unknown) => calls.push(event),
  };
  runtime.api.image({
    source: { bundle: "logo.png" },
    style: { width: 120, height: 60 },
    ...handlers,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: {
      image: {
        source: { request: 1, value: { bundle: "logo.png" } },
        load_start: true,
        load: true,
        error: true,
      },
    },
  });
  runtime.api.image({
    source: { bundle: "logo.png" },
    style: { width: 120, height: 60 },
    ...handlers,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.event({
    node: 65536,
    kind: "image_load_start",
    priority: "default",
    request: 1,
  });
  runtime.api.image({
    source: { file: "next.png" },
    resizeMode: "cover",
    style: { width: 120, height: 60 },
    ...handlers,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        source: { set: { request: 2, value: { file: "next.png" } } },
        resize_mode: { set: "cover" },
      },
    },
  ]);
  runtime.event({
    node: 65536,
    kind: "image_error",
    priority: "default",
    request: 1,
    code: "decode",
  });
  runtime.event({
    node: 65536,
    kind: "image_load",
    priority: "default",
    request: 2,
    width: 80,
    height: 40,
  });
  runtime.event({
    node: 65536,
    kind: "image_error",
    priority: "default",
    request: 2,
    code: "denied",
  });
  expect(calls).toEqual([
    "start",
    { width: 80, height: 40 },
    { code: "denied" },
  ]);
  runtime.api.unmount();
  runtime.drain();
  runtime.event({
    node: 65536,
    kind: "image_load_start",
    priority: "default",
    request: 2,
  });
  expect(calls).toHaveLength(3);
});

test("Image validates source unions and padding even when TypeScript is bypassed", () => {
  for (const props of [
    {},
    { source: { bundle: "a", file: "b" } },
    { source: { uri: "http://x" } },
    { source: { bundle: 3 } },
    { source: { file: "x".repeat(4097) } },
    { source: { bundle: "a" }, resizeMode: "repeat" },
    { source: { bundle: "a" }, style: { padding: 0 } },
    { source: { bundle: "a" }, hoverStyle: { padding: 1 } },
  ]) {
    const runtime = realm(script);
    runtime.api.image(props);
    runtime.drain();
    expect(runtime.batches).toHaveLength(0);
    expect(runtime.errors.length).toBeGreaterThan(0);
  }
});

scenario("text-input", (runtime) => {
  runtime.api.input({
    defaultValue: "hello😀",
    placeholder: "Type here",
    maxLength: 30,
    onChangeText: () => {},
    onSubmit: () => {},
  });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toEqual({
    op: "create",
    id: 65536,
    kind: {
      text_input: {
        default_value: "hello😀",
        placeholder: "Type here",
        max_length_utf16: 30,
        focusable: true,
        change_text: true,
        submit: true,
      },
    },
  });
  runtime.api.input({
    defaultValue: "ignored",
    placeholder: "New hint",
    maxLength: 30,
    onChangeText: () => {},
    onSubmit: () => {},
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { placeholder: { set: "New hint" } } },
  ]);
  runtime.api.unmount();
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "remove", parent: 0, child: 65536 },
    { op: "destroy", id: 65536 },
  ]);
});
test.each([false, true])(
  "change_text commits before submit with pending default work: %s",
  (pendingDefaultWork) => {
    const runtime = realm(script);
    const submitted: string[] = [];
    runtime.api.editor((text) => submitted.push(text));
    runtime.drain();
    const mountedBatches = runtime.batches.length;
    if (pendingDefaultWork) {
      runtime.api.queueEditorText("pending default update");
      expect(runtime.batches).toHaveLength(mountedBatches);
    }
    runtime.event({
      node: 65537,
      kind: "change_text",
      priority: "discrete",
      text: "typed😀",
      revision: 7,
      selection: { anchor: 7, head: 5 },
      composing: null,
      sync: false,
    });
    // No task drain between delivery and the assertions: native delivery must flush.
    expect(runtime.batches).toHaveLength(mountedBatches + 1);
    expect(runtime.batches.at(-1)?.ops).toEqual([
      { op: "text", id: 65539, text: "typed😀" },
    ]);
    runtime.event({ node: 65537, kind: "submit", priority: "discrete" });
    expect(submitted).toEqual(["typed😀"]);
    runtime.drain();
    runtime.event({ node: 65537, kind: "submit", priority: "discrete" });
    expect(submitted).toEqual(["typed😀", "typed😀"]);
    expect(runtime.errors).toEqual([]);
  },
);

test("TextInput dispatch uses committed handlers and passes metadata unchanged", () => {
  const runtime = realm(script);
  const calls: unknown[] = [];
  runtime.api.input({
    onChangeText: () => calls.push("old change"),
    onSubmit: () => calls.push("old submit"),
  });
  runtime.drain();
  runtime.api.input({
    onChangeText: (...args: unknown[]) => calls.push(args),
    onSubmit: (...args: unknown[]) => calls.push(args),
  });
  // A scheduled render must not publish its handlers before commit.
  runtime.event({ node: 65536, kind: "submit", priority: "discrete" });
  expect(calls).toEqual(["old submit"]);
  runtime.drain();
  for (const composing of [{ start: 1, end: 3 }, null]) {
    const selection = { anchor: 3, head: 1 };
    runtime.event({
      node: 65536,
      kind: "change_text",
      priority: "discrete",
      text: "a😀",
      revision: Number.MAX_SAFE_INTEGER,
      selection,
      composing,
      sync: false,
    });
    expect(calls.at(-1)).toEqual([
      "a😀",
      { revision: Number.MAX_SAFE_INTEGER, selection, composing },
    ]);
    const latest = calls.at(-1) as [
      string,
      { selection: unknown; composing: unknown },
    ];
    expect(latest[1].selection).toBe(selection);
    expect(latest[1].composing).toBe(composing);
  }
  runtime.event({ node: 65536, kind: "submit", priority: "discrete" });
  expect(calls.at(-1)).toEqual([]);
  expect(calls).toHaveLength(4);
  expect(runtime.errors).toEqual([]);
});

test("TextInput snapshots survive hiding while interactions and unmounted targets are dropped", () => {
  const runtime = realm(script);
  let calls = 0;
  const props = {
    onChangeText: () => calls++,
    onSubmit: () => calls++,
  };
  function deliver(node = 65537) {
    runtime.event({
      node,
      kind: "change_text",
      priority: "discrete",
      text: "a",
      revision: 1,
      selection: { anchor: 1, head: 1 },
      composing: null,
      sync: false,
    });
    runtime.event({ node, kind: "submit", priority: "discrete" });
  }
  runtime.api.inputTree(props);
  runtime.drain();
  deliver();
  expect(calls).toBe(2);
  runtime.api.inputTree({});
  runtime.drain();
  deliver();
  expect(calls).toBe(2);
  let expected = 2;
  for (const render of [
    () => runtime.api.inputTree({ ...props, hidden: true }),
    () => runtime.api.inputTree(props, true),
    () => runtime.api.inputTree(props, false, "hidden"),
  ]) {
    render();
    runtime.drain();
    deliver();
    expect(calls).toBe(++expected);
  }
  runtime.api.inputTree(props);
  runtime.drain();
  deliver();
  expect(calls).toBe(expected + 2);
  runtime.api.unmount();
  runtime.drain();
  deliver();
  deliver(123456);
  expect(calls).toBe(expected + 2);
  expect(runtime.errors).toEqual([]);
});

test.each(["input", "ancestor", "activity"] as const)(
  "a final composition snapshot reaches a %s-hidden input after blur",
  (hiddenBy) => {
    const runtime = realm(script);
    const calls: unknown[] = [];
    const props = {
      onBlur: () => calls.push("blur"),
      onChangeText: (text: string, metadata: unknown) =>
        calls.push([text, metadata]),
    };
    runtime.api.inputTree(props);
    runtime.drain();
    const snapshot = {
      node: 65537,
      kind: "change_text" as const,
      priority: "discrete" as const,
      text: "にほn",
      revision: 1,
      selection: { anchor: 3, head: 3 },
      composing: { start: 0, end: 3 },
      sync: false,
    };
    runtime.event(snapshot);
    calls.length = 0;
    runtime.api.inputTree(
      hiddenBy === "input" ? { ...props, hidden: true } : props,
      hiddenBy === "ancestor",
      hiddenBy === "activity" ? "hidden" : "visible",
    );
    runtime.drain();
    runtime.event({ node: 65537, kind: "blur", priority: "discrete" });
    runtime.event({ ...snapshot, revision: 2, composing: null });
    expect(calls).toEqual([
      "blur",
      [
        "にほn",
        { revision: 2, selection: snapshot.selection, composing: null },
      ],
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("TextInput handler errors are contained and later events still dispatch", () => {
  const runtime = realm(script);
  let submits = 0;
  runtime.api.input({
    onChangeText: () => {
      throw Error("change failed");
    },
    onSubmit: () => {
      submits++;
      throw Error("submit failed");
    },
  });
  runtime.drain();
  runtime.event({
    node: 65536,
    kind: "change_text",
    priority: "discrete",
    text: "",
    revision: 0,
    selection: { anchor: 0, head: 0 },
    composing: null,
    sync: false,
  });
  runtime.event({ node: 65536, kind: "submit", priority: "discrete" });
  expect(submits).toBe(1);
  expect(runtime.errors.map((error) => error[0])).toEqual([
    "Tansy event handler failed",
    "Tansy event handler failed",
  ]);
});

scenario("text-lifecycle", (runtime) => {
  runtime.api.text("0");
  runtime.drain();
  expect(runtime.batches[0]?.ops).toEqual([
    { op: "create", id: 65536, kind: { text: {} } },
    { op: "create", id: 65537, kind: { raw: "0" } },
    { op: "append", parent: 65536, child: 65537 },
    { op: "append", parent: 0, child: 65536 },
  ]);
  runtime.api.text("1");
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: 65537, text: "1" },
  ]);
  runtime.api.text("1");
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.unmount();
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "remove", parent: 0, child: 65536 },
    { op: "destroy", id: 65536 },
  ]);
});
scenario("list-edits", (runtime) => {
  for (const values of [
    ["a", "b", "c"],
    ["c", "a", "b"],
    ["front", "c", "a", "middle", "b", "end"],
    ["c", "a", "middle", "b", "end"],
    ["c", "a", "b", "end"],
    ["c", "a", "b"],
    [],
    ["new"],
  ]) {
    runtime.api.list(values);
    runtime.drain();
  }
});
scenario("props-and-replacement", (runtime) => {
  runtime.api.props({ padding: 2 }, () => {});
  runtime.drain();
  runtime.api.props({ padding: 3 }, () => {});
  runtime.drain();
  runtime.api.props({ padding: 3 });
  runtime.drain();
  runtime.api.text("replacement");
  runtime.drain();
  runtime.api.nested();
  runtime.drain();
  runtime.api.fragment();
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("error-boundary", (runtime) => {
  runtime.api.error();
  runtime.drain();
  expect(runtime.errors.length).toBeGreaterThan(0);
  // Every value React reports reaches native, which recognises heap exhaustion,
  // before it is logged; ordinary errors are still logged as before.
  expect(runtime.caught.length).toBeGreaterThan(0);
  expect(
    runtime.caught.every((value) => String(value) === "Error: render failure"),
  ).toBe(true);
  expect(runtime.errors.map((error) => error[1])).toEqual(runtime.caught);
});
scenario("abandoned-suspense", (runtime) => {
  runtime.api.suspense();
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({ op: "create", id: 65536 });
  runtime.api.reveal();
  runtime.drain();
  runtime.api.resuspend();
  runtime.drain();
  runtime.api.reveal();
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("hidden-activity", (runtime) => {
  runtime.api.activity("visible");
  runtime.drain();
  runtime.api.activity("hidden");
  runtime.drain();
  runtime.api.activity("visible");
  runtime.drain();
  runtime.api.activity("hidden");
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("strict-events", (runtime) => {
  runtime.api.strict();
  runtime.drain();
  const press = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind,
  );
  if (press?.op !== "create") throw Error("Missing button");
  runtime.press(press.id);
  expect(runtime.batches).toHaveLength(2);
  runtime.press(press.id);
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "text", id: 65538, text: "2" },
  ]);
  runtime.api.unmount();
  runtime.drain();
  const count = runtime.batches.length;
  runtime.press(press.id);
  runtime.press(90000);
  expect(runtime.batches).toHaveLength(count);
});
scenario("raw-hidden-update", (runtime) => {
  runtime.api.rawActivity("visible", "old");
  runtime.drain();
  runtime.api.rawActivity("hidden", "old");
  runtime.drain();
  runtime.api.rawActivity("hidden", "latest");
  runtime.drain();
  runtime.api.rawActivity("visible", "latest");
  runtime.drain();
  runtime.api.rawActivity("hidden", "latest");
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("hidden-prop", (runtime) => {
  runtime.api.hiddenProp(true);
  runtime.drain();
  runtime.api.hiddenProp(false);
  runtime.drain();
  runtime.api.hiddenProp(true);
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("scroll-view", (runtime) => {
  runtime.api.scroll(false, ["a", "b"]);
  runtime.drain();
  // A viewport View with scroll, wrapping a content View that carries
  // contentContainerStyle and never shrinks along the scroll axis.
  expect(runtime.batches[0]?.ops.slice(0, 2)).toEqual([
    {
      op: "create",
      id: 65536,
      kind: {
        view: {
          style: { height: { points: 120 }, direction: "column" },
          scroll: "vertical",
        },
      },
    },
    {
      op: "create",
      id: 65537,
      kind: { view: { style: { shrink: 0, padding: [4, 4, 4, 4], gap: 2 } } },
    },
  ]);
  runtime.api.scroll(true, ["a", "b"]);
  runtime.drain();
  // React commits a child's update before its parent's.
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65537,
      props: {
        style: {
          set: { shrink: 0, direction: "row", padding: [4, 4, 4, 4], gap: 2 },
        },
      },
    },
    {
      op: "patch",
      id: 65536,
      props: {
        style: { set: { height: { points: 120 }, direction: "row" } },
        scroll: { set: "horizontal" },
      },
    },
  ]);
  // Rows change; the axis does not, so no scroll patch is sent.
  runtime.api.scroll(true, ["a", "b", "c"]);
  runtime.drain();
  expect(
    runtime.batches[2]?.ops.some(
      (op) => op.op === "patch" && op.props.scroll !== undefined,
    ),
  ).toBe(false);
  runtime.api.unmount();
  runtime.drain();
  // A host View's scroll prop is set, patched and reset like press and hidden.
  runtime.api.hostScroll("both");
  runtime.drain();
  runtime.api.hostScroll("vertical");
  runtime.drain();
  runtime.api.hostScroll(undefined);
  runtime.drain();
  runtime.api.hostScroll("none");
  runtime.drain();
  runtime.api.hostScroll("horizontal");
  runtime.drain();
  // "none" equals an absent prop, so that commit sends nothing.
  const host = runtime.batches.slice(-4);
  const view = host[0]?.ops.find((op) => op.op === "create");
  if (view?.op !== "create") throw Error("Missing host scroll view");
  expect(view.kind).toEqual({ view: { scroll: "both" } });
  expect(host.slice(1).map((batch) => batch.ops)).toEqual([
    [{ op: "patch", id: view.id, props: { scroll: { set: "vertical" } } }],
    [{ op: "patch", id: view.id, props: { scroll: "reset" } }],
    [{ op: "patch", id: view.id, props: { scroll: { set: "horizontal" } } }],
  ]);
  runtime.api.unmount();
  runtime.drain();
});
scenario("accessibility", (runtime) => {
  const props = () => ({
    view: { accessibilityRole: "toolbar", accessibilityLabel: "Tools" },
    // The ARIA alias wins over the React Native name.
    text: {
      accessibilityRole: "header",
      "aria-label": "Heading",
      accessibilityLabel: "ignored",
    },
    span: { "aria-hidden": true, accessibilityElementsHidden: false },
    pressable: {},
    input: {
      accessibilityLabel: "Name",
      accessibilityHint: "",
      accessibilityState: { disabled: true, busy: false },
    },
    image: {
      accessibilityLabel: "Logo",
      accessibilityHint: "Company logo",
      accessibilityState: { selected: false, checked: "mixed" },
    },
  });
  runtime.api.accessible(props());
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    { role: "toolbar", label: "Tools" },
    { role: "header", label: "Heading" },
    { hidden: true },
    // Pressable defaults its role; its label Text declares nothing.
    { role: "button" },
    undefined,
    { label: "Name", state: { disabled: true } },
    {
      label: "Logo",
      hint: "Company logo",
      state: { selected: false, checked: "mixed" },
    },
  ]);
  // Fresh but equal props send nothing.
  runtime.api.accessible(props());
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // One changed label is one patch of the whole declaration.
  runtime.api.accessible({
    ...props(),
    view: { accessibilityRole: "toolbar", accessibilityLabel: "Actions" },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        accessibility: { set: { role: "toolbar", label: "Actions" } },
      },
    },
  ]);
  // Clearing every prop resets; an explicit role overrides Pressable's default; an
  // empty label and false flags equal absence.
  runtime.api.accessible({
    ...props(),
    view: { accessibilityRole: "toolbar", accessibilityLabel: "Actions" },
    pressable: { accessibilityRole: "link" },
    image: { accessibilityLabel: "", accessibilityState: { busy: false } },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: 65541,
      props: { accessibility: { set: { role: "link" } } },
    },
    { op: "patch", id: 65545, props: { accessibility: "reset" } },
  ]);
});
// Not a golden scenario, so the reconciler fixtures stay unchanged by v25.
test("tooltip reaches the declaration on every component and equal props send nothing", () => {
  const runtime = realm(script);
  const props = (tooltip: string) => ({
    view: { tooltip: `view ${tooltip}` },
    text: { accessibilityRole: "header", tooltip: `text ${tooltip}` },
    span: { tooltip: `span ${tooltip}` },
    pressable: { accessibilityLabel: "Bold", tooltip: `pressable ${tooltip}` },
    input: { tooltip: "" },
    image: { accessibilityHint: "Logo", tooltip: `image ${tooltip}` },
  });
  runtime.api.accessible(props("a"));
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    { tooltip: "view a" },
    { role: "header", tooltip: "text a" },
    { tooltip: "span a" },
    { role: "button", label: "Bold", tooltip: "pressable a" },
    undefined,
    // An empty tooltip equals absence.
    undefined,
    { hint: "Logo", tooltip: "image a" },
  ]);
  // Fresh but equal props send nothing.
  runtime.api.accessible(props("a"));
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A changed tooltip is one whole-declaration patch per node, in commit order;
  // removing the only declared field resets.
  runtime.api.accessible({
    ...props("a"),
    pressable: { accessibilityLabel: "Bold", tooltip: "pressable b" },
    input: { tooltip: "Name" },
    view: {},
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65541,
      props: {
        accessibility: {
          set: { role: "button", label: "Bold", tooltip: "pressable b" },
        },
      },
    },
    {
      op: "patch",
      id: 65544,
      props: { accessibility: { set: { tooltip: "Name" } } },
    },
    { op: "patch", id: 65536, props: { accessibility: "reset" } },
  ]);
  for (const batch of runtime.batches)
    expect(batchSchema.safeParse(batch).success).toBe(true);
  // ScrollView takes it like every other accessibility prop.
  runtime.api.scrollAccessibility({ tooltip: "Scrolls" });
  runtime.drain();
  expect(
    runtime.batches
      .at(-1)
      ?.ops.some(
        (op) =>
          op.op === "create" &&
          "view" in op.kind &&
          op.kind.view.accessibility?.tooltip === "Scrolls",
      ),
  ).toBe(true);
});
test("accessibilityValue reaches the declaration and equal props send nothing", () => {
  const runtime = realm(script);
  const props = (chosen: string) => ({
    view: {},
    text: {},
    span: {},
    pressable: {
      accessibilityRole: "combobox",
      accessibilityLabel: "Size",
      accessibilityValue: { text: chosen },
    },
    input: { accessibilityValue: { text: "" } },
    image: { accessibilityValue: {} },
  });
  runtime.api.accessible(props("Medium"));
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    undefined,
    undefined,
    undefined,
    { role: "combobox", label: "Size", value: { text: "Medium" } },
    undefined,
    // An empty text and an empty value object equal absence.
    undefined,
    undefined,
  ]);
  // Fresh but equal value objects send nothing.
  runtime.api.accessible(props("Medium"));
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A changed value is one whole-declaration patch; an emptied value drops the field.
  runtime.api.accessible(props("Large"));
  runtime.drain();
  runtime.api.accessible(props(""));
  runtime.drain();
  expect(runtime.batches.slice(1).map((batch) => batch.ops)).toEqual([
    [
      {
        op: "patch",
        id: 65541,
        props: {
          accessibility: {
            set: { role: "combobox", label: "Size", value: { text: "Large" } },
          },
        },
      },
    ],
    [
      {
        op: "patch",
        id: 65541,
        props: { accessibility: { set: { role: "combobox", label: "Size" } } },
      },
    ],
  ]);
  for (const batch of runtime.batches)
    expect(batchSchema.safeParse(batch).success).toBe(true);
});
test("numeric accessibilityValue joins a single commit and equal props send nothing", () => {
  const runtime = realm(script);
  const props = (chosen: number | undefined) => ({
    view: {},
    text: {},
    span: {},
    pressable: {
      accessibilityRole: "progressbar",
      accessibilityLabel: "Size",
      accessibilityValue:
        chosen === undefined ? {} : { now: chosen, min: 0, max: 1 },
    },
    input: { accessibilityValue: { text: "" } },
    image: { accessibilityValue: {} },
  });
  runtime.api.accessible(props(0));
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    undefined,
    undefined,
    undefined,
    { role: "progressbar", label: "Size", value: { now: 0, min: 0, max: 1 } },
    undefined,
    // An empty text and an empty value object equal absence.
    undefined,
    undefined,
  ]);
  // Fresh but equal value objects send nothing.
  runtime.api.accessible(props(0));
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A changed value is one whole-declaration patch; an emptied value drops the field.
  runtime.api.accessible(props(0.4));
  runtime.drain();
  runtime.api.accessible(props(undefined));
  runtime.drain();
  expect(runtime.batches.slice(1).map((batch) => batch.ops)).toEqual([
    [
      {
        op: "patch",
        id: 65541,
        props: {
          accessibility: {
            set: {
              role: "progressbar",
              label: "Size",
              value: { now: 0.4, min: 0, max: 1 },
            },
          },
        },
      },
    ],
    [
      {
        op: "patch",
        id: 65541,
        props: {
          accessibility: { set: { role: "progressbar", label: "Size" } },
        },
      },
    ],
  ]);
  for (const batch of runtime.batches)
    expect(batchSchema.safeParse(batch).success).toBe(true);
});
scenario("hover-press", (runtime) => {
  const style = { padding: 4, backgroundColor: "#ffffff" };
  const onPress = () => {};
  runtime.api.pressable({
    style,
    hoverStyle: { backgroundColor: "#eeeeee" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    link: { color: "#ff0000" },
    onPress,
  });
  runtime.drain();
  // Pressable is a View with press; overlays are sent once, as wire styles, and the
  // pressed padding is completed from the base style.
  expect(runtime.batches[0]?.ops.slice(0, 2)).toEqual([
    {
      op: "create",
      id: 65536,
      kind: {
        view: {
          focusable: true,
          style: { padding: [4, 4, 4, 4], background: [255, 255, 255, 255] },
          hover_style: { background: [238, 238, 238, 255] },
          pressed_style: {
            background: [221, 221, 221, 255],
            padding: [8, 4, 4, 4],
          },
          press: true,
          accessibility: { role: "button" },
        },
      },
    },
    {
      op: "create",
      id: 65537,
      kind: {
        text: {
          style: { cursor: "pointer" },
          hover_style: { color: [255, 0, 0, 255] },
        },
      },
    },
  ]);
  // A new hover overlay patches only hover_style.
  runtime.api.pressable({
    style,
    hoverStyle: { backgroundColor: "#cccccc" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    link: { color: "#ff0000" },
    onPress,
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { hover_style: { set: { background: [204, 204, 204, 255] } } },
    },
  ]);
  // Equal overlays in new objects send nothing.
  runtime.api.pressable({
    style: { ...style },
    hoverStyle: { backgroundColor: "#cccccc" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    link: { color: "#ff0000" },
    onPress,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  // A new base padding re-completes the pressed padding; removing overlays resets.
  runtime.api.pressable({
    style: { padding: 6, backgroundColor: "#ffffff" },
    hoverStyle: { backgroundColor: "#cccccc" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    onPress,
  });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65537, props: { hover_style: "reset" } },
    {
      op: "patch",
      id: 65536,
      props: {
        style: {
          set: { padding: [6, 6, 6, 6], background: [255, 255, 255, 255] },
        },
        pressed_style: {
          set: { background: [221, 221, 221, 255], padding: [8, 6, 6, 6] },
        },
      },
    },
  ]);
  runtime.api.pressable({ style });
  runtime.drain();
  expect(runtime.batches[3]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        style: {
          set: { padding: [4, 4, 4, 4], background: [255, 255, 255, 255] },
        },
        hover_style: "reset",
        pressed_style: "reset",
        press: { set: false },
      },
    },
  ]);
  // Hover and press-down send JS nothing; a completed press is one event.
  let presses = 0;
  runtime.api.pressable({ style, onPress: () => presses++ });
  runtime.drain();
  runtime.press(65536);
  expect(presses).toBe(1);
  runtime.api.unmount();
  runtime.drain();
});
test("an invalid overlay is a developer error before anything is sent", () => {
  const runtime = realm(script);
  runtime.api.badOverlay();
  runtime.drain();
  expect(String(runtime.errors.flat())).toContain(
    "View hoverStyle.gap: invalid value -1",
  );
  // Only the boundary's fallback Text is mounted; the invalid View never reaches native.
  expect(
    runtime.batches
      .flatMap((batch) => batch.ops)
      .some((op) => op.op === "create" && "view" in op.kind),
  ).toBe(false);
});
test("Text rejects the scroll prop before anything is sent", () => {
  const runtime = realm(script);
  runtime.api.textScroll();
  runtime.drain();
  expect(String(runtime.errors.flat())).toContain("Text cannot scroll");
  expect(
    runtime.batches
      .flatMap((batch) => batch.ops)
      .some(
        (op) =>
          op.op === "create" && "text" in op.kind && "scroll" in op.kind.text,
      ),
  ).toBe(false);
});
test("startup version, roots and stopped commits are checked", () => {
  expect(() => realm(script, { version: 3 })).toThrow("protocol mismatch");
  const runtime = realm(script, { failCommit: true });
  runtime.api.text("first");
  runtime.drain();
  expect(runtime.errors).toHaveLength(1);
  expect(() => runtime.api.text("next")).toThrow("session stopped");
});
test("multiple concurrent roots share one allocation sequence", () => {
  const runtime = realm(script, { roots: [0, 1] });
  runtime.api.text("first");
  runtime.drain();
  runtime.api.second();
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "create", id: 65538, kind: { text: {} } },
    { op: "create", id: 65539, kind: { raw: "second window" } },
    { op: "append", parent: 65538, child: 65539 },
    { op: "append", parent: 1, child: 65538 },
  ]);
});

test("same style reference is not re-read and equivalent styles emit nothing", () => {
  const runtime = realm(script);
  let reads = 0;
  const style = {
    get gap() {
      reads++;
      return 2;
    },
  };
  runtime.api.props(style, () => {});
  runtime.drain();
  const afterMount = reads;
  runtime.api.props(style, () => {});
  runtime.drain();
  expect(reads).toBe(afterMount);
  expect(runtime.batches).toHaveLength(1);
  runtime.api.props({ gap: 2 }, () => {});
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
});

test("latest handler, contained errors, fatal session", () => {
  const runtime = realm(script);
  let calls = 0;
  runtime.api.props({}, () => {
    calls++;
  });
  runtime.drain();
  runtime.press(65536);
  expect(calls).toBe(1);
  runtime.api.props({}, () => {
    calls += 2;
    throw Error("handler");
  });
  runtime.drain();
  runtime.press(65536);
  expect(calls).toBe(3);
  expect(runtime.errors).toHaveLength(1);
  runtime.fatal();
  runtime.fatal();
  expect(runtime.errors).toHaveLength(2);
  expect(() => runtime.api.text("stopped")).toThrow("session stopped");
  runtime.press(65536);
  expect(calls).toBe(3);
});
test("slider events are accepted and reach no other handler before Slider exists", () => {
  const runtime = realm(script);
  let calls = 0;
  runtime.api.props({}, () => {
    calls++;
  });
  runtime.drain();
  const batches = runtime.batches.length;
  for (const sync of [false, true])
    runtime.event({
      node: 65536,
      kind: "value_change",
      value: -0.5,
      revision: 9_007_199_254_740_991,
      sync,
      priority: "discrete",
    });
  runtime.event({ node: 65536, kind: "slide_start", priority: "discrete" });
  runtime.event({ node: 65536, kind: "slide_end", priority: "discrete" });
  runtime.drain();
  expect(calls).toBe(0);
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(batches);
  // The session is unaffected: a later press still dispatches.
  runtime.press(65536);
  expect(calls).toBe(1);
});
test("raw text gets a component-specific developer error", () => {
  const runtime = realm(script);
  runtime.api.invalid();
  runtime.drain();
  expect(String(runtime.errors.flat())).toContain(
    "View cannot contain raw text",
  );
});
test("counter production and development bundles work in a bare realm", async () => {
  for (const production of [true, false]) {
    const result = await bundle({
      entry: "examples/counter/src/index.tsx",
      outfile: "/tmp/tansy-counter-test.js",
      write: false,
      production,
    });
    const code = result.outputFiles?.find((file) =>
      file.path.endsWith(".js"),
    )?.text;
    if (!code) throw Error("Missing bundle");
    const runtime = realm(code);
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    const button = runtime.batches[0]?.ops.find(
      (op) => op.op === "create" && "view" in op.kind && op.kind.view?.press,
    );
    if (button?.op !== "create") throw Error("Missing button");
    runtime.press(button.id);
    expect(runtime.batches[1]?.ops).toEqual([
      { op: "text", id: 65538, text: "1" },
    ]);
    expect([...runtime.missing]).toEqual([]);
    if (production)
      console.log(
        `Counter bundle: ${code.length} bytes, gzip ${gzipSync(code).length} bytes`,
      );
  }
});
test("every golden has a scenario", () => {
  // The three modal-* goldens are generated by modal.test.ts, and the two
  // text-input-multiline* goldens by text-input-multiline.test.ts.
  // The five section-list-* goldens are generated by section-list.test.ts, and the
  // five windowed sticky-pin goldens by list-sticky-pin.test.ts. The two menu-*
  // goldens and context-menu are generated by menu.test.ts. Picker-open-choose
  // is generated by picker.test.ts; window-hooks by window-hooks.test.ts.
  // Segmented-control is generated by segmented-control.test.ts, and
  // popover-open-close and popover-nested-open by popover.test.ts; list-selection by
  // list-selection.test.ts; split-view by split-view.test.ts; outline-list by
  // outline-list.test.ts; sheet-open-close by sheet.test.ts; stepper by
  // stepper.test.ts; table-mount and table-sort-resize by table.test.ts;
  // combobox-open-commit by combo-box.test.ts; date-picker by date-picker.test.ts;
  // date-picker-overlay and date-calendar-edge-page by date-calendar.test.ts.
  expect(
    readdirSync(
      new URL("../../../fixtures/reconciler/", import.meta.url),
    ).filter((name) => name.endsWith(".json")),
  ).toHaveLength(71);
});

test("dependency probe folding preserves application globals", async () => {
  const result = await build({
    stdin: {
      contents: `globalThis.window={value:1}; globalThis.reportError=()=>2; globalThis.AbortController=()=>3; globalThis.__REACT_DEVTOOLS_GLOBAL_HOOK__=4; globalThis.IS_REACT_ACT_ENVIRONMENT=5; globalThis.result=[window.value,reportError(),AbortController(),__REACT_DEVTOOLS_GLOBAL_HOOK__,IS_REACT_ACT_ENVIRONMENT];`,
    },
    bundle: true,
    write: false,
    format: "iife",
    define: hostDefines(false),
    plugins: hostPlugins(),
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw Error("Missing bundle");
  const globals: { result?: number[] } = {};
  runInNewContext(code, globals);
  expect(globals.result).toEqual([1, 2, 3, 4, 5]);
});

scenario("focus-keyboard", (runtime) => {
  const modifiers = {
    control: false,
    alt: false,
    shift: true,
    platform: false,
    function: false,
  };
  const calls: unknown[] = [];
  runtime.api.pressable({
    style: { padding: 4 },
    focusStyle: { paddingTop: 8 },
    onFocus: () => calls.push("old"),
    onBlur: () => calls.push("old"),
    onKeyDown: () => calls.push("old"),
    onKeyUp: () => calls.push("old"),
  });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toEqual({
    op: "create",
    id: 65536,
    kind: {
      view: {
        style: { padding: [4, 4, 4, 4] },
        focus_style: { padding: [8, 4, 4, 4] },
        focusable: true,
        accessibility: { role: "button" },
      },
    },
  });
  const props = {
    style: { padding: 4 },
    focusStyle: { paddingTop: 10 },
    onFocus: () => calls.push("focus"),
    onBlur: () => calls.push("blur"),
    onKeyDown: (event: unknown) => calls.push(event),
    onKeyUp: (event: unknown) => calls.push(event),
  };
  runtime.api.pressable(props);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { focus_style: { set: { padding: [10, 4, 4, 4] } } },
    },
  ]);
  for (const kind of ["focus", "blur"] as const)
    runtime.event({ node: 65536, kind, priority: "discrete" });
  runtime.event({
    node: 65536,
    kind: "key_down",
    key: "a",
    modifiers,
    repeat: true,
    priority: "discrete",
  });
  runtime.event({
    node: 65536,
    kind: "key_up",
    key: "a",
    modifiers,
    priority: "discrete",
  });
  expect(calls).toEqual([
    "focus",
    "blur",
    { key: "a", modifiers, repeat: true },
    { key: "a", modifiers },
  ]);
  runtime.api.pressable({ ...props, hidden: true });
  runtime.drain();
  runtime.event({ node: 65536, kind: "blur", priority: "discrete" });
  expect(calls).toHaveLength(5);
  runtime.api.pressable({ focusable: false });
  runtime.drain();
  runtime.event({ node: 65536, kind: "focus", priority: "discrete" });
  runtime.api.unmount();
  runtime.drain();
  runtime.event({ node: 65536, kind: "blur", priority: "discrete" });
  runtime.event({
    node: 65536,
    kind: "key_down",
    key: "a",
    modifiers,
    repeat: false,
    priority: "discrete",
  });
  expect(calls).toHaveLength(5);
});

scenario("list-mount", (runtime) => {
  runtime.api.virtualList(["a", "b", "c"]);
  runtime.drain();
});
scenario("list-insert", (runtime) => {
  runtime.api.virtualList(["a", "c"]);
  runtime.drain();
  runtime.api.virtualList(["a", "b", "c"]);
  runtime.drain();
  expect(runtime.batches[1]?.ops.some((op) => op.op === "insert")).toBe(true);
});
scenario("list-remove", (runtime) => {
  runtime.api.virtualList(["a", "b", "c"]);
  runtime.drain();
  runtime.api.virtualList(["a", "c"]);
  runtime.drain();
  expect(runtime.batches[1]?.ops.some((op) => op.op === "remove")).toBe(true);
});
scenario("list-move", (runtime) => {
  runtime.api.virtualList(["a", "b", "c", "d"]);
  runtime.drain();
  runtime.api.virtualList(["a", "c", "b", "d"]);
  runtime.drain();
  expect(runtime.batches[1]?.ops.map((op) => op.op)).toEqual([
    "remove",
    "insert",
  ]);
});
scenario("list-extent", (runtime) => {
  runtime.api.virtualList(["a"]);
  runtime.drain();
  runtime.api.virtualList(["a"], 50);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { axis: "vertical", item_extent: 50 } } },
    },
  ]);
});

// Controlled TextInput. `Controlled` renders View(65536) > [TextInput(65537),
// Text(65538) > Raw(65539) showing "=" and the parent's value].
const CONTROLLED = 65537;
function controlledSnapshot(
  runtime: ReturnType<typeof realm>,
  text: string,
  revision: number,
  sync: boolean,
  composing: { start: number; end: number } | null = null,
  selection = { anchor: text.length, head: text.length },
) {
  runtime.event({
    node: CONTROLLED,
    kind: "change_text",
    priority: "discrete",
    text,
    revision,
    selection,
    composing,
    sync,
  });
}
/** A request whose selection defaults to a caret at the end of `text`. */
function request(
  expected: number,
  text: string,
  selection = { anchor: text.length, head: text.length },
) {
  return {
    op: "set_input_state",
    id: CONTROLLED,
    expected_revision: expected,
    text,
    selection,
  };
}
const caret = (offset: number) => ({ anchor: offset, head: offset });
/** The batches committed since `start`, as op lists. */
function since(runtime: ReturnType<typeof realm>, start: number) {
  return runtime.batches.slice(start).map((batch) => batch.ops);
}

// Every batch here is also applied by the Rust golden runner to a tree that sees no
// native typing, so only acknowledged revisions appear; typing races are tested below.
scenario("text-input-controlled", (runtime) => {
  const changes: unknown[] = [];
  const record = (text: string, revision: number) =>
    changes.push([text, revision]);
  runtime.api.controlled("accept", "hey", { defaultValue: "ignored" }, record);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.batches[0]?.ops[1]).toEqual({
    op: "create",
    id: CONTROLLED,
    kind: {
      text_input: { focusable: true, value: "hey", change_text: true },
    },
  });
  expect(runtime.warnings).toHaveLength(1);
  runtime.api.setParentValue("hello");
  runtime.drain();
  expect(since(runtime, 1)).toEqual([
    [request(0, "hello"), { op: "text", id: 65539, text: "=hello" }],
  ]);
  // The acknowledgement updates bookkeeping only: no handler, no request, no batch.
  controlledSnapshot(runtime, "hello", 1, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  // A value equal to the native text, and an unchanged re-render, send nothing.
  runtime.api.controlled("accept", "hey", {}, record);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  // Lowering the limit: the request goes first, while the old limit still holds.
  runtime.api.controlled("accept", "hey", { maxLength: 2 }, record);
  runtime.api.setParentValue("ok");
  runtime.drain();
  expect(since(runtime, 2)).toEqual([
    [
      request(1, "ok"),
      { op: "patch", id: CONTROLLED, props: { max_length_utf16: { set: 2 } } },
      { op: "text", id: 65539, text: "=ok" },
    ],
  ]);
  controlledSnapshot(runtime, "ok", 2, true);
  // Raising it: the patch goes first, so the longer value fits.
  runtime.api.controlled("accept", "hey", { maxLength: 10 }, record);
  runtime.api.setParentValue("longer");
  runtime.drain();
  expect(since(runtime, 3)).toEqual([
    [
      { op: "patch", id: CONTROLLED, props: { max_length_utf16: { set: 10 } } },
      request(2, "longer"),
      { op: "text", id: 65539, text: "=longer" },
    ],
  ]);
  controlledSnapshot(runtime, "longer", 3, true);
  runtime.api.unmount();
  runtime.drain();
  expect(changes).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

function mountControlled(
  policy: "accept" | "reject" | "upper" | "filter" | "none",
  initial = "",
) {
  const runtime = realm(script);
  const changes: [string, number][] = [];
  runtime.api.controlled(policy, initial, {}, (text, revision) =>
    changes.push([text, revision]),
  );
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  return { runtime, changes };
}

test("a controlled input whose parent accepts each keystroke sends no requests", () => {
  const { runtime, changes } = mountControlled("accept");
  controlledSnapshot(runtime, "a", 1, false);
  controlledSnapshot(runtime, "ab", 2, false);
  // Delivery commits synchronously; the only ops mirror the value in the Text.
  expect(since(runtime, 1)).toEqual([
    [{ op: "text", id: 65539, text: "=a" }],
    [{ op: "text", id: 65539, text: "=ab" }],
  ]);
  expect(changes).toEqual([
    ["a", 1],
    ["ab", 2],
  ]);
  expect(runtime.errors).toEqual([]);
});

test.each(["reject", "none"] as const)(
  "a controlled input whose parent ignores typing (%s) reasserts its value against the latest revision",
  (policy) => {
    const { runtime, changes } = mountControlled(policy, "keep");
    controlledSnapshot(runtime, "keepx", 1, false);
    expect(since(runtime, 1)).toEqual([[request(1, "keep")]]);
    // Native typed again before the request applied; that edit reaches JS first.
    controlledSnapshot(runtime, "keepxy", 2, false);
    expect(since(runtime, 2)).toEqual([[request(2, "keep")]]);
    // The stale request's resync names a revision already requested against.
    controlledSnapshot(runtime, "keepxy", 2, true);
    // The acknowledgement matches the value: the loop ends.
    controlledSnapshot(runtime, "keep", 3, true);
    runtime.drain();
    expect(runtime.batches).toHaveLength(3);
    expect(changes).toEqual(
      policy === "reject"
        ? [
            ["keepx", 1],
            ["keepxy", 2],
          ]
        : [],
    );
    expect(runtime.errors).toEqual([]);
  },
);

test("a parent that transforms the text gets one request per edit and no feedback", () => {
  const { runtime, changes } = mountControlled("upper");
  controlledSnapshot(runtime, "a", 1, false);
  // One commit carries the mirrored Text and the request: one batch.
  expect(since(runtime, 1)).toEqual([
    [request(1, "A"), { op: "text", id: 65539, text: "=A" }],
  ]);
  for (let delivery = 0; delivery < 3; delivery++)
    controlledSnapshot(runtime, "A", 2, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  controlledSnapshot(runtime, "Ab", 3, false);
  expect(since(runtime, 2)).toEqual([
    [request(3, "AB"), { op: "text", id: 65539, text: "=AB" }],
  ]);
  expect(changes).toEqual([
    ["a", 1],
    ["Ab", 3],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("an uppercase transform typed mid-text keeps the caret where the user typed", () => {
  const { runtime } = mountControlled("upper", "ABCD");
  // The user typed "x" between "B" and "C"; the caret follows it, at 3 of 5.
  controlledSnapshot(runtime, "ABxCD", 1, false, null, caret(3));
  expect(since(runtime, 1)).toEqual([
    [request(1, "ABXCD", caret(3)), { op: "text", id: 65539, text: "=ABXCD" }],
  ]);
  // A backward selection keeps its direction.
  controlledSnapshot(runtime, "ABXCD", 2, true, null, caret(3));
  controlledSnapshot(runtime, "AbXCD", 3, false, null, { anchor: 4, head: 1 });
  // The parent's value is unchanged, so the request is the commit's only op.
  expect(since(runtime, 2)).toEqual([
    [request(3, "ABXCD", { anchor: 4, head: 1 })],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a filter transform maps the caret before the preserved suffix", () => {
  const { runtime } = mountControlled("filter", "ab");
  // Digits pasted between "a" and "b" leave the caret at 5 of 6, before "b".
  controlledSnapshot(runtime, "a1234b", 1, false, null, caret(5));
  expect(since(runtime, 1)).toEqual([[request(1, "ab", caret(1))]]);
  controlledSnapshot(runtime, "ab", 2, true, null, caret(1));
  // A caret at the end of the native text stays at the end of the request.
  controlledSnapshot(runtime, "ab1", 3, false, null, caret(3));
  expect(since(runtime, 2)).toEqual([[request(3, "ab", caret(2))]]);
  expect(runtime.errors).toEqual([]);
});

test("a mapped selection never splits a surrogate pair", () => {
  const { runtime } = mountControlled("filter", "😀");
  // Native "1😀" (3 UTF-16 units), selected backward from the end to after "1".
  controlledSnapshot(runtime, "1😀", 1, false, null, { anchor: 3, head: 1 });
  // The suffix keeps both endpoints at the same distance from its end.
  expect(since(runtime, 1)).toEqual([
    [request(1, "😀", { anchor: 2, head: 0 })],
  ]);
  expect(runtime.errors).toEqual([]);
});

test.each([
  {
    name: "rejected middle insertion",
    value: "abcd",
    native: "abxcd",
    selection: caret(3),
    mapped: caret(2),
  },
  {
    name: "rejected middle deletion",
    value: "abcd",
    native: "acd",
    selection: caret(1),
    mapped: caret(2),
  },
  {
    name: "range spanning the changed middle",
    value: "abXYcd",
    native: "abzcd",
    selection: { anchor: 1, head: 4 },
    mapped: { anchor: 1, head: 5 },
  },
  {
    name: "backward range spanning the changed middle",
    value: "abXYcd",
    native: "abzcd",
    selection: { anchor: 4, head: 1 },
    mapped: { anchor: 5, head: 1 },
  },
  {
    name: "surrogate pairs in the prefix and suffix",
    value: "😀ab😀",
    native: "😀axb😀",
    selection: { anchor: 2, head: 4 },
    mapped: { anchor: 2, head: 3 },
  },
  {
    name: "surrogate pair in the replaced middle",
    value: "a😀b",
    native: "axyb",
    selection: caret(2),
    mapped: caret(3),
  },
  {
    name: "shared low surrogate requires boundary fix-up",
    value: "😀x",
    native: "\u{1fa00}x",
    selection: caret(0),
    mapped: caret(0),
  },
  {
    name: "shared high surrogate keeps the new middle whole",
    value: "😁x",
    native: "😀yx",
    selection: caret(2),
    mapped: caret(2),
  },
  {
    name: "non-overlapping prefix and suffix in repeated text",
    value: "aaa",
    native: "aaaa",
    selection: caret(3),
    mapped: caret(3),
  },
])(
  "controlled caret mapping: $name",
  ({ value, native, selection, mapped }) => {
    const { runtime } = mountControlled("reject", value);
    controlledSnapshot(runtime, native, 1, false, null, selection);
    expect(since(runtime, 1)).toEqual([[request(1, value, mapped)]]);
    expect(runtime.errors).toEqual([]);
  },
);

test.each([
  { initial: "abcd", selection: caret(2), value: "WXYZ" },
  { initial: "abcd", selection: caret(0), value: "WXYZ" },
  { initial: "", selection: caret(0), value: "hello" },
])(
  "programmatic replacement maps $initial to $value at the new end",
  ({ initial, selection, value }) => {
    const { runtime } = mountControlled("accept", initial);
    controlledSnapshot(runtime, initial, 1, true, null, selection);
    runtime.api.setParentValue(value);
    runtime.drain();
    expect(since(runtime, 1)).toEqual([
      [request(1, value), { op: "text", id: 65539, text: `=${value}` }],
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("a resync of an unseen revision reasserts once without calling onChangeText", () => {
  const { runtime, changes } = mountControlled("reject");
  controlledSnapshot(runtime, "a", 1, false);
  expect(since(runtime, 1)).toEqual([[request(1, "")]]);
  // Request 1 was stale; the resync carries revision 2, which JS had not seen.
  controlledSnapshot(runtime, "ab", 2, true);
  expect(since(runtime, 2)).toEqual([[request(2, "")]]);
  expect(changes).toEqual([["a", 1]]);
  // A re-render with unchanged props while that request is in flight sends nothing.
  runtime.api.controlled("reject", "", {}, () => {});
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("composition defers a controlled request until the composition ends", () => {
  const { runtime, changes } = mountControlled("reject");
  controlledSnapshot(runtime, "に", 1, false, { start: 0, end: 1 });
  controlledSnapshot(runtime, "にほ", 2, true, { start: 0, end: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  controlledSnapshot(runtime, "日本", 3, false);
  expect(since(runtime, 1)).toEqual([[request(3, "")]]);
  expect(changes).toEqual([
    ["に", 1],
    ["日本", 3],
  ]);
});

test("a handler error still reasserts the controlled value", () => {
  const runtime = realm(script);
  runtime.api.controlled("none", "v", {
    onChangeText: () => {
      throw Error("change failed");
    },
  });
  runtime.drain();
  controlledSnapshot(runtime, "vx", 1, false);
  expect(since(runtime, 1)).toEqual([[request(1, "v")]]);
  expect(runtime.errors).toHaveLength(1);
});

test("unmounting a controlled input drops its later snapshots", () => {
  const { runtime, changes } = mountControlled("reject", "v");
  runtime.api.unmount();
  runtime.drain();
  const batches = runtime.batches.length;
  controlledSnapshot(runtime, "vx", 1, false);
  controlledSnapshot(runtime, "vx", 1, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(batches);
  expect(changes).toEqual([]);
});

test("switching a mounted TextInput between value and defaultValue warns once and patches nothing", () => {
  const { runtime } = mountControlled("reject", "v");
  // Every commit while the mode differs would warn again without the latch.
  for (const placeholder of ["one", "two", "three"]) {
    runtime.api.controlled("reject", "v", {
      value: undefined,
      defaultValue: "d",
      placeholder,
    });
    runtime.drain();
  }
  expect(runtime.batches).toHaveLength(4);
  expect(runtime.warnings).toHaveLength(1);
  // Only the placeholder changed natively.
  expect(
    since(runtime, 1)
      .flat()
      .every((op) => op.op === "patch"),
  ).toBe(true);
  const batches = runtime.batches.length;
  // Without a value there is nothing to reassert.
  controlledSnapshot(runtime, "vx", 1, false);
  runtime.drain();
  expect(runtime.batches).toHaveLength(batches);
  // An uncontrolled input never sends requests, even when given a value later.
  const uncontrolled = realm(script);
  uncontrolled.api.input({ defaultValue: "d" });
  uncontrolled.drain();
  uncontrolled.api.input({ defaultValue: "d", value: "forced" });
  uncontrolled.drain();
  uncontrolled.event({
    node: 65536,
    kind: "change_text",
    priority: "discrete",
    text: "dx",
    revision: 1,
    selection: { anchor: 2, head: 2 },
    composing: null,
    sync: false,
  });
  expect(uncontrolled.batches).toHaveLength(1);
  expect(uncontrolled.warnings).toHaveLength(1);
});

test.each(
  [10, 1000, 10000].flatMap((count) =>
    [false, true].map((decorated) => ({ count, decorated })),
  ),
)(
  "removing the first of $count List rows (decorated=$decorated) permits later commits",
  ({ count, decorated }) => {
    const runtime = realm(script);
    const rows = Array.from({ length: count }, (_, index) => String(index));
    runtime.api.virtualList(rows, 36, decorated);
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    runtime.api.virtualList(rows.slice(1), 36, decorated);
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches[1]?.ops.map((op) => op.op)).toEqual([
      "remove",
      "destroy",
    ]);
    runtime.api.text("Semantics");
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches).toHaveLength(3);
  },
  // The 10k cases mount real React trees (~0.7 s idle, past 5 s at load 28); the
  // timeout only catches hangs, so it must not track machine load.
  60_000,
);

test("ScrollView publishes accessibility on the viewport and patches canonically", () => {
  const runtime = realm(script);
  runtime.api.scrollAccessibility({
    accessibilityLabel: "Viewport",
    "aria-label": "Contents",
    accessibilityRole: "list",
    accessibilityHint: "Scroll",
    accessibilityState: { busy: true },
  });
  runtime.drain();
  const creates = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.kind.view] : [],
  );
  expect(creates?.[0]?.accessibility).toEqual({
    label: "Contents",
    role: "list",
    hint: "Scroll",
    state: { busy: true },
  });
  expect(creates?.[1]).not.toHaveProperty("accessibility");
  runtime.api.scrollAccessibility({
    "aria-label": "Contents",
    accessibilityRole: "list",
    accessibilityHint: "Scroll",
    accessibilityState: { busy: true, disabled: false },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.scrollAccessibility({ "aria-hidden": true });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { accessibility: { set: { hidden: true } } },
    },
  ]);
  runtime.api.scrollAccessibility({});
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { accessibility: "reset" } },
  ]);
});

test("List item accessibility labels wrapper rows and equal callback results send nothing", () => {
  const runtime = realm(script);
  runtime.api.rowAccessibility("Row ");
  runtime.drain();
  const creates = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.kind.view.accessibility] : [],
  );
  expect(creates).toEqual([
    undefined,
    { role: "button", label: "Row a", state: { selected: true } },
    { role: "button", label: "Row b", state: { selected: false } },
  ]);
  runtime.api.rowAccessibility("Row ");
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.rowAccessibility("Item ");
  runtime.drain();
  expect(runtime.batches[1]?.ops).toMatchObject([
    { op: "patch", props: { accessibility: { set: { label: "Item a" } } } },
    { op: "patch", props: { accessibility: { set: { label: "Item b" } } } },
  ]);
});

scenario("list-estimate", (runtime) => {
  runtime.api.virtualList(["a"], 40, false, true);
  runtime.drain();
  runtime.api.virtualList(["a"], 50, false, true);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { axis: "vertical", estimated_item_extent: 50 } } },
    },
  ]);
  runtime.api.virtualList(["a"], 50, false, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
});

for (const field of ["transitionDuration", "transitionEasing"] as const) {
  test(`changing only ${field} emits one patch and unchanged emits none`, () => {
    const runtime = realm(script);
    const before = field === "transitionDuration" ? 100 : "ease_in";
    const after = field === "transitionDuration" ? 200 : "ease_out";
    runtime.api.props({ [field]: before });
    runtime.drain();
    runtime.api.props({ [field]: after });
    runtime.drain();
    expect(runtime.batches).toHaveLength(2);
    const wireField =
      field === "transitionDuration"
        ? "transition_duration"
        : "transition_easing";
    expect(runtime.batches[1]?.ops).toEqual([
      {
        op: "patch",
        id: 65536,
        props: { style: { set: { [wireField]: after } } },
      },
    ]);
    runtime.api.props({ [field]: after });
    runtime.drain();
    expect(runtime.batches).toHaveLength(2);
  });
}

test("production host forwarding reuses React-owned props", async () => {
  const result = await build({
    stdin: {
      contents: `import {View, Text, Image} from './src/index.ts';
        const props = Object.freeze({accessibilityLabel:'row', style:{height:36}});
        for (const component of [View, Text, Image]) {
          const element = component(props);
          if (element.props !== props) throw new Error('host forwarding copied props');
        }`,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
  const output = result.outputFiles[0]?.text;
  if (!output) throw new Error("Missing forwarding test bundle");
  runInNewContext(output);
});

test("List fixed and estimated mode switches emit exactly one list patch each", () => {
  const runtime = realm(script);
  runtime.api.virtualList(["a", "b"], 40, false, false);
  runtime.drain();
  for (const [index, estimated] of [true, false].entries()) {
    runtime.api.virtualList(["a", "b"], 40, false, estimated);
    runtime.drain();
    expect(runtime.batches).toHaveLength(index + 2);
    expect(runtime.batches[index + 1]?.ops).toEqual([
      {
        op: "patch",
        id: 65536,
        props: {
          list: {
            set: {
              axis: "vertical",
              ...(estimated
                ? { estimated_item_extent: 40 }
                : { item_extent: 40 }),
            },
          },
        },
      },
    ]);
    runtime.api.virtualList(["a", "b"], 40, false, estimated);
    runtime.drain();
    expect(runtime.batches).toHaveLength(index + 2);
  }
});

function rowsOps(runtime: ReturnType<typeof realm>, batch: number) {
  return runtime.batches[batch]?.ops.filter((op) => op.op === "list_rows");
}

scenario("list-windowed-mount", (runtime) => {
  const data = Array.from({ length: 20 }, (_, index) => String(index));
  runtime.api.windowList(data);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(rowsOps(runtime, 0)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 20,
      mounted: [{ start: 0, count: 10 }],
      splices: [{ at: 0, remove: 0, insert: 20 }],
    },
  ]);
  runtime.api.windowList(data);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

scenario("list-windowed-prepend", (runtime) => {
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.rowPress();
  runtime.drain();
  const before = runtime.batches.length;
  runtime.api.windowList(["z", "a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before + 1);
  const operations = runtime.batches.at(-1)?.ops ?? [];
  expect(
    operations.some((op) => op.op === "create" || op.op === "destroy"),
  ).toBe(false);
  expect(
    operations.filter((op) => op.op === "text").map((op) => op.text),
  ).toContain(":1:1");
  expect(rowsOps(runtime, before)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 4,
      mounted: [{ start: 1, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 1 }],
    },
  ]);
  runtime.api.windowList(["z", "a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before + 1);
});

scenario("list-windowed-remove-all", (runtime) => {
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.windowList([]);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 0,
      mounted: [],
      splices: [{ at: 0, remove: 3, insert: 0 }],
    },
  ]);
});

scenario("list-windowed-range", (runtime) => {
  runtime.api.windowList(["a", "b", "c", "d"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.listRange({ revision: 0, start: 2, end: 4, focus: null });
  runtime.drain();
  runtime.api.listRange({ revision: 1, start: 0, end: 1, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.listRange({ revision: 1, start: 2, end: 4, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 4,
      mounted: [
        { start: 0, count: 1 },
        { start: 2, count: 2 },
      ],
    },
  ]);
  runtime.api.listRange({ revision: 1, start: 2, end: 4, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
});

scenario("list-windowed-toggle", (runtime) => {
  const data = ["a", "b", "c"];
  runtime.api.windowList(data, { windowed: false, initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 0)).toEqual([]);
  runtime.api.windowList(data, { initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 1)?.[0]).toMatchObject({
    revision: 1,
    count: 3,
    splices: [{ at: 0, remove: 0, insert: 3 }],
  });
  runtime.api.windowList(data, { windowed: false, initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 2)).toEqual([]);
  runtime.api.windowList(data, { initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 3)?.[0]).toMatchObject({ revision: 1, count: 3 });
  expect(runtime.batches).toHaveLength(4);
});

test("windowed data edits without a key-order change send text only", () => {
  const runtime = realm(script);
  runtime.api.windowList([{ id: "a", label: "before" }]);
  runtime.drain();
  runtime.api.windowList([{ id: "a", label: "after" }]);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: 65540, text: "after" },
  ]);
});

test("non-windowed output ignores initialNumToRender", () => {
  const ordinary = realm(script);
  const configured = realm(script);
  ordinary.api.windowList(["a", "b"], { windowed: false });
  configured.api.windowList(["a", "b"], {
    windowed: false,
    initialNumToRender: 0,
  });
  ordinary.drain();
  configured.drain();
  expect(configured.batches).toEqual(ordinary.batches);
});

test("windowed zero initial reservoir and empty data emit canonical declarations", () => {
  for (const data of [[], ["a"]]) {
    const runtime = realm(script);
    runtime.api.windowList(data, { initialNumToRender: 0 });
    runtime.drain();
    expect(rowsOps(runtime, 0)?.[0]).toMatchObject({
      count: data.length,
      revision: data.length === 0 ? 0 : 1,
      mounted: [],
    });
  }
});

test("data that arrives after an empty windowed mount mounts the initial reservoir", () => {
  const runtime = realm(script);
  runtime.api.windowList([], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 3,
      mounted: [{ start: 0, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 3 }],
    },
  ]);
});

test("a discarded windowed render diffs against the last committed data", () => {
  const runtime = realm(script);
  runtime.api.windowList(["a", "b"], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.windowList([{ id: "a", label: "blocked" }, "b", "extra"], {
    initialNumToRender: 2,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.windowList(["z", "a", "b"], { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 3,
      mounted: [{ start: 1, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 1 }],
    },
  ]);
});

test("successive edits and a later request use the latest mapped window", () => {
  const runtime = realm(script);
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.windowList(["x", "a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.windowList(["y", "x", "a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 2)?.[0]).toMatchObject({
    revision: 3,
    mounted: [{ start: 2, count: 1 }],
  });
  runtime.api.listRange({ revision: 2, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  runtime.api.listRange({ revision: 3, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(rowsOps(runtime, 3)?.[0]).toEqual({
    op: "list_rows",
    id: 65536,
    revision: 3,
    count: 5,
    mounted: [{ start: 3, count: 2 }],
  });
  runtime.api.windowList(["y", "x", "a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(4);
});

test("the latest queued range can cancel a pending change before commit", () => {
  const runtime = realm(script);
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.listRange({ revision: 1, start: 1, end: 3, focus: null });
  runtime.api.listRange({ revision: 1, start: 0, end: 1, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
});

/** The id of the session's windowed list View, from its create op. */
function windowedListId(runtime: ReturnType<typeof realm>): number {
  for (const batch of runtime.batches)
    for (const op of batch.ops)
      if (
        op.op === "create" &&
        "view" in op.kind &&
        op.kind.view.list?.windowed
      )
        return op.id;
  throw new Error("No windowed list was created");
}

function listRange(
  runtime: ReturnType<typeof realm>,
  node: number,
  request: {
    revision: number;
    start: number;
    end: number;
    focus: number | null;
    drag?: number | null;
  },
) {
  runtime.event({
    node,
    kind: "list_range",
    priority: "continuous",
    drag: null,
    ...request,
  });
}

const sixRows = ["a", "b", "c", "d", "e", "f"];

/** Row labels a batch creates, in op order. */
function createdRows(batch: Batch | undefined) {
  return (batch?.ops ?? []).flatMap((op) =>
    op.op === "create" && "raw" in op.kind && /^[a-z]$/.test(op.kind.raw)
      ? [op.kind.raw]
      : [],
  );
}

scenario("list-windowed-dispatch", (runtime) => {
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  const list = windowedListId(runtime);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  const moved = runtime.batches[1]?.ops ?? [];
  expect(moved.filter((op) => op.op === "destroy")).toHaveLength(2);
  expect(createdRows(runtime.batches[1])).toEqual(["d", "e"]);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [{ start: 3, count: 2 }],
    },
  ]);
  // A focus pin outside the requested range mounts one extra row as its own run.
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops.some((op) => op.op === "destroy")).toBe(false);
  expect(createdRows(runtime.batches[2])).toEqual(["a"]);
  expect(rowsOps(runtime, 2)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [
        { start: 0, count: 1 },
        { start: 3, count: 2 },
      ],
    },
  ]);
  listRange(runtime, list, { revision: 0, start: 0, end: 2, focus: null });
  runtime.drain();
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("a range request neither flushes synchronously nor waits behind default work", () => {
  const runtime = realm(script, { roots: [0, 1] });
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  // React 19 renders sync, continuous and default lanes of one root together, so
  // priorities are told apart across roots: another root's default render is
  // scheduled first. A discrete dispatch would commit during the event, a default
  // one after that render; continuous work is scheduled ahead of it.
  runtime.api.second();
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  expect(runtime.batches).toHaveLength(1);
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [{ start: 3, count: 2 }],
    },
  ]);
  expect(runtime.batches[2]?.ops.at(-1)).toMatchObject({
    op: "append",
    parent: 1,
  });
});

test.each([
  ["the List's own hidden prop", { hidden: true }, {}],
  ["a hidden ancestor View", {}, { hidden: true }],
] as const)(
  "a range request on a List hidden by %s is applied",
  (_, options, wrap) => {
    const runtime = realm(script);
    runtime.api.sessionList(
      sixRows,
      { initialNumToRender: 2, ...options },
      wrap,
    );
    runtime.drain();
    const list = windowedListId(runtime);
    listRange(runtime, list, { revision: 1, start: 4, end: 6, focus: null });
    runtime.drain();
    expect(runtime.batches).toHaveLength(2);
    expect(createdRows(runtime.batches[1])).toEqual(["e", "f"]);
    expect(rowsOps(runtime, 1)?.[0]).toMatchObject({
      revision: 1,
      mounted: [{ start: 4, count: 2 }],
    });
  },
);

scenario("list-windowed-activity", (runtime) => {
  // Mounted visible, so its effects connect before the Activity hides it.
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  runtime.api.sessionList(
    sixRows,
    { initialNumToRender: 2 },
    { mode: "hidden" },
  );
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(createdRows(runtime.batches[2])).toEqual(["d", "e"]);
  // Each edit committed while hidden diffs against the previous hidden commit.
  runtime.api.sessionList(
    ["z", ...sixRows],
    { initialNumToRender: 2 },
    { mode: "hidden" },
  );
  runtime.drain();
  runtime.api.sessionList(
    ["y", "z", ...sixRows],
    { initialNumToRender: 2 },
    { mode: "hidden" },
  );
  runtime.drain();
  expect([rowsOps(runtime, 3), rowsOps(runtime, 4)]).toEqual([
    [
      {
        op: "list_rows",
        id: list,
        revision: 2,
        count: 7,
        mounted: [{ start: 4, count: 2 }],
        splices: [{ at: 0, remove: 0, insert: 1 }],
      },
    ],
    [
      {
        op: "list_rows",
        id: list,
        revision: 3,
        count: 8,
        mounted: [{ start: 5, count: 2 }],
        splices: [{ at: 0, remove: 0, insert: 1 }],
      },
    ],
  ]);
  // Showing reconnects effects without re-declaring rows; a stale request after the
  // edits is still rejected and a current one applies once.
  runtime.api.sessionList(["y", "z", ...sixRows], { initialNumToRender: 2 });
  runtime.drain();
  expect(rowsOps(runtime, 5)).toEqual([]);
  listRange(runtime, list, { revision: 1, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(6);
  listRange(runtime, list, { revision: 3, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(7);
  expect(createdRows(runtime.batches[6])).toEqual(["y", "z"]);
  expect(rowsOps(runtime, 6)?.[0]).toMatchObject({
    revision: 3,
    mounted: [{ start: 0, count: 2 }],
  });
  listRange(runtime, list, { revision: 3, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(7);
  expect(runtime.errors).toEqual([]);
});

test("a List first mounted inside a hidden Activity accepts range requests and edits", () => {
  const runtime = realm(script);
  const hidden = { mode: "hidden" } as const;
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 }, hidden);
  runtime.drain();
  const list = windowedListId(runtime);
  const before = runtime.batches.length;
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before + 1);
  expect(createdRows(runtime.batches[before])).toEqual(["d", "e"]);
  runtime.api.sessionList(["z", ...sixRows], { initialNumToRender: 2 }, hidden);
  runtime.drain();
  expect(rowsOps(runtime, before + 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 2,
      count: 7,
      mounted: [{ start: 4, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 1 }],
    },
  ]);
});

test("range requests for a destroyed List or a View without a handler are dropped", () => {
  const runtime = realm(script);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2, windowed: false });
  runtime.drain();
  // The ordinary list View is the only `list` View; it installs no handler.
  const ordinary = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  if (ordinary?.op !== "create") throw new Error("Missing ordinary list");
  listRange(runtime, ordinary.id, {
    revision: 0,
    start: 0,
    end: 2,
    drag: null,
    focus: null,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  runtime.api.text("gone");
  runtime.drain();
  const count = runtime.batches.length;
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(count);
  expect(runtime.errors).toEqual([]);
});

test("a later range request replaces an earlier one before commit", () => {
  const runtime = realm(script);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  listRange(runtime, list, { revision: 1, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  listRange(runtime, list, { revision: 1, start: 1, end: 3, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(createdRows(runtime.batches[1])).toEqual(["c"]);
  expect(rowsOps(runtime, 1)?.[0]).toMatchObject({
    revision: 1,
    mounted: [{ start: 1, count: 2 }],
  });
});

/** Core's per-batch op limit (`tansy_core::MAX_OPS`); a larger batch is fatal. */
const CORE_MAX_OPS = 100_000;

test("a large insertion inside the mounted window mounts a bounded reservoir", () => {
  const runtime = realm(script);
  const data = Array.from({ length: 200 }, (_, index) => `r${index}`);
  runtime.api.windowList(data, { initialNumToRender: 50 });
  runtime.drain();
  const inserted = Array.from({ length: 100_000 }, (_, index) => `n${index}`);
  runtime.api.windowList(
    [...data.slice(0, 20), ...inserted, ...data.slice(20)],
    { initialNumToRender: 50 },
  );
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  // Every committed batch has passed the wire schema in `realm`.
  expect(runtime.batches).toHaveLength(2);
  const batch = runtime.batches[1];
  expect(batch?.ops.length).toBeLessThan(CORE_MAX_OPS);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 100_200,
      mounted: [{ start: 0, count: 512 }],
      splices: [{ at: 20, remove: 0, insert: 100_000 }],
    },
  ]);
  // Rows 20..49 left the reservoir; 492 inserted rows joined it.
  const ops = batch?.ops ?? [];
  expect(ops.filter((op) => op.op === "destroy")).toHaveLength(30);
  expect(
    ops.filter((op) => op.op === "create" && "view" in op.kind),
  ).toHaveLength(2 * 492);
});

test("a coarse 10 to 1M data replacement mounts a bounded reservoir", () => {
  const runtime = realm(script);
  const data = Array.from({ length: 10 }, (_, index) => `r${index}`);
  runtime.api.windowList(data);
  runtime.drain();
  const next = Array.from({ length: 1_000_000 }, (_, index) =>
    index === 0 ? "r0" : `n${index}`,
  );
  runtime.api.windowList(next);
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops.length).toBeLessThan(CORE_MAX_OPS);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 1_000_000,
      mounted: [{ start: 0, count: 512 }],
      splices: [{ at: 1, remove: 9, insert: 999_999 }],
    },
  ]);
});

test("range requests past the committed count are ignored and valid ones still apply", () => {
  const runtime = realm(script);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  listRange(runtime, list, { revision: 1, start: 4, end: 7, focus: null });
  runtime.drain();
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: 6 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
  listRange(runtime, list, { revision: 1, start: 4, end: 6, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [
        { start: 0, count: 1 },
        { start: 4, count: 2 },
      ],
    },
  ]);
});

scenario("selectable", (runtime) => {
  runtime.api.selectable();
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  const created = runtime.batches[0]?.ops.filter((op) => op.op === "create");
  expect(created?.[0]).toMatchObject({ kind: { text: {} } });
  expect(created?.[1]).toMatchObject({ kind: { text: { selectable: true } } });
  runtime.api.selectable(false);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.selectable(true);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { selectable: { set: true } } },
  ]);
  runtime.api.selectable(true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.selectable(false);
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { selectable: "reset" } },
  ]);
  runtime.api.selectable();
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
});

test("focusGroup emits canonical declarations, equal props send nothing, removal resets", () => {
  const runtime = realm(script);
  runtime.api.accessible({ view: { focusGroup: {} } });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: {
      view: {
        focus_group: { orientation: "both", wrap: true, activation: "manual" },
      },
    },
  });
  runtime.api.accessible({
    view: {
      focusGroup: { orientation: "both", wrap: true, activation: "manual" },
    },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({
    view: {
      focusGroup: {
        orientation: "horizontal",
        wrap: false,
        activation: "automatic",
      },
    },
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        focus_group: {
          set: {
            orientation: "horizontal",
            wrap: false,
            activation: "automatic",
          },
        },
      },
    },
  ]);
  runtime.api.accessible({ view: {} });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_group: "reset" } },
  ]);
});

test("focusGroup columns is sent only when declared and compared with the rest", () => {
  const runtime = realm(script);
  const canonical = { orientation: "both", wrap: true, activation: "manual" };
  runtime.api.accessible({ view: { focusGroup: { columns: 7 } } });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { view: { focus_group: { ...canonical, columns: 7 } } },
  });
  runtime.api.accessible({
    view: { focusGroup: { ...canonical, columns: 7 } },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({ view: { focusGroup: { columns: 6 } } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { focus_group: { set: { ...canonical, columns: 6 } } },
    },
  ]);
  runtime.api.accessible({ view: { focusGroup: {} } });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_group: { set: canonical } } },
  ]);
  runtime.api.accessible({
    view: {},
    pressable: { focusGroup: { columns: 1024 } },
  });
  runtime.drain();
  expect(runtime.batches[3]?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { focus_group: "reset" },
  });
  expect(
    runtime.batches[3]?.ops.some(
      (op) =>
        op.op === "patch" &&
        JSON.stringify(op.props.focus_group) ===
          JSON.stringify({ set: { ...canonical, columns: 1024 } }),
    ),
  ).toBe(true);
});

test.each([
  { columns: 0 },
  { columns: 1025 },
  { columns: 7.5 },
  { columns: "7" },
  { columns: null },
  { orientation: "horizontal", columns: 7 },
  { orientation: "vertical", columns: 7 },
])("invalid grid focusGroup %j fails before a batch", (focusGroup) => {
  const runtime = realm(script);
  runtime.api.accessible({ view: { focusGroup } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Invalid focusGroup declaration",
  );
});

test("focusGroup rejects Text before a batch is submitted", () => {
  const runtime = realm(script);
  runtime.api.accessible({ text: { focusGroup: {} } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Text does not support focusGroup",
  );
});

test("focusEntry is sent as declared, patched and reset, and an equal value sends nothing (v52)", () => {
  const runtime = realm(script);
  const focusGroup = { columns: 7 };
  runtime.api.accessible({ view: { focusGroup, focusEntry: 3 } });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { view: { focus_entry: 3 } },
  });
  runtime.api.accessible({ view: { focusGroup, focusEntry: 3 } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({ view: { focusGroup, focusEntry: 0 } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_entry: { set: 0 } } },
  ]);
  runtime.api.accessible({ view: { focusGroup } });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_entry: "reset" } },
  ]);
  // Pressable forwards it like focusGroup.
  runtime.api.accessible({
    view: { focusGroup },
    pressable: { focusGroup, focusEntry: 4294967295 },
  });
  runtime.drain();
  expect(
    runtime.batches[3]?.ops.some(
      (op) =>
        op.op === "patch" &&
        JSON.stringify(op.props.focus_entry) ===
          JSON.stringify({ set: 4294967295 }),
    ),
  ).toBe(true);
});

test("inactiveStyle is sent on View, Text, spans, Pressable, TextInput and Image, patched and reset, and an equal value sends nothing (v53)", () => {
  const runtime = realm(script);
  const dim = { opacity: 0.4 };
  const grey = { color: "#b2b2b2" };
  const props = {
    view: { inactiveStyle: dim },
    text: { inactiveStyle: grey },
    span: { inactiveStyle: grey },
    pressable: { inactiveStyle: { backgroundColor: "#f2f2f2" } },
    input: { inactiveStyle: grey },
    image: { inactiveStyle: dim },
  };
  runtime.api.accessible(props);
  runtime.drain();
  const declared = (runtime.batches[0]?.ops ?? []).flatMap((op) => {
    if (op.op !== "create" || "raw" in op.kind) return [];
    const kind = Object.values(op.kind)[0] as { inactive_style?: unknown };
    return [kind.inactive_style];
  });
  // View, Text, span, Pressable, its unstyled label, TextInput, Image.
  expect(declared).toEqual([
    { opacity: 0.4 },
    { color: [178, 178, 178, 255] },
    { color: [178, 178, 178, 255] },
    { background: [242, 242, 242, 255] },
    undefined,
    { color: [178, 178, 178, 255] },
    { opacity: 0.4 },
  ]);
  // An equal declaration, even a new object, sends nothing.
  runtime.api.accessible({ ...props, view: { inactiveStyle: { ...dim } } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A change patches only that node; removing it resets.
  runtime.api.accessible({
    ...props,
    view: { inactiveStyle: { opacity: 0.5 } },
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { inactive_style: { set: { opacity: 0.5 } } },
    },
  ]);
  runtime.api.accessible({ ...props, view: {} });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { inactive_style: "reset" } },
  ]);
  // Edges complete from `style`, as for the other overlays.
  runtime.api.accessible({
    ...props,
    view: { style: { padding: 4 }, inactiveStyle: { paddingTop: 8 } },
  });
  runtime.drain();
  expect(runtime.batches[3]?.ops).toContainEqual(
    expect.objectContaining({
      op: "patch",
      id: 65536,
      props: expect.objectContaining({
        inactive_style: { set: { padding: [8, 4, 4, 4] } },
      }),
    }),
  );
});

test("inactiveStyle is rejected on the control kinds and padding on Image", () => {
  for (const type of ["Slider", "Stepper", "ActivityIndicator"])
    expect(() =>
      inactiveOverlay({ inactiveStyle: { opacity: 0.4 } }, type),
    ).toThrow(`${type} does not support inactiveStyle`);
  for (const type of ["View", "Text", "TextInput", "Image"])
    expect(inactiveOverlay({ inactiveStyle: { opacity: 0.4 } }, type)).toEqual({
      opacity: 0.4,
    });
  const runtime = realm(script);
  runtime.api.image({
    source: { bundle: "a" },
    inactiveStyle: { padding: 1 },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Image cannot have padding",
  );
});

test.each([-1, 2 ** 32, 7.5, "7", null, Number.NaN, Number.POSITIVE_INFINITY])(
  "invalid focusEntry %j fails before a batch",
  (focusEntry) => {
    const runtime = realm(script);
    runtime.api.accessible({ view: { focusGroup: {}, focusEntry } });
    runtime.drain();
    expect(runtime.batches).toHaveLength(0);
    expect(runtime.errors.flat().join(" ")).toContain(
      "Invalid focusEntry on View",
    );
  },
);

test("focusEntry rejects Text before a batch is submitted", () => {
  const runtime = realm(script);
  runtime.api.accessible({ text: { focusEntry: 0 } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Invalid focusEntry on Text",
  );
});

test.each([
  null,
  [],
  { extra: true },
  { orientation: "diagonal" },
  { wrap: 1 },
  { activation: "AUTO" },
])("invalid focusGroup %j fails before a batch", (focusGroup) => {
  const runtime = realm(script);
  runtime.api.accessible({ view: { focusGroup } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Invalid focusGroup declaration",
  );
});

test("list reorder interest changes once and equal declarations send nothing", () => {
  const runtime = realm(script);
  const list = { axis: "vertical", item_extent: 32 };
  runtime.api.accessible({ view: { list } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({ view: { list: { ...list, reorder: true } } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { ...list, reorder: true } } },
    },
  ]);
  runtime.api.accessible({ view: { list: { ...list, reorder: true } } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.accessible({ view: { list } });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { list: { set: list } } },
  ]);
});

function listDeclaration(runtime: ReturnType<typeof realm>): {
  list: number;
  rows: number[];
} {
  const batch = runtime.batches.at(-1);
  const list = batch?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  if (list?.op !== "create") throw new Error("Missing list declaration");
  const rows =
    batch?.ops.flatMap((op) =>
      op.op === "append" && op.parent === list.id ? [op.child] : [],
    ) ?? [];
  return { list: list.id, rows };
}

scenario("drag-drop-api", (runtime) => {
  const dropped: unknown[] = [];
  runtime.api.dndView({
    onFileDrop: (event: unknown) => dropped.push(event),
    dropStyle: { borderColor: "#123456" },
  });
  runtime.drain();
  const target = runtime.batches[0]?.ops.find((op) => op.op === "create");
  if (target?.op !== "create") throw new Error("Missing drop target");
  expect("view" in target.kind && target.kind.view).toMatchObject({
    drop: { files: true },
    drop_style: { border_color: [18, 52, 86, 255] },
  });
  runtime.event({
    node: target.id,
    kind: "drop_files",
    x: 5,
    y: 6,
    files: [{ name: "photo.png", handle: 7, path: null }],
    total: 2,
    priority: "discrete",
  });
  expect(dropped).toEqual([
    {
      x: 5,
      y: 6,
      files: [{ name: "photo.png", handle: 7, path: null }],
      total: 2,
    },
  ]);
  runtime.api.image({ source: { dropped: 7 } });
  runtime.drain();
  const data = ["a", "b", "c"];
  runtime.api.dndList(data, {
    onReorder: () => {},
    getReorderAnnouncement: (item: string, to: number) =>
      `${item} at ${to + 1}`,
  });
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[0];
  if (row === undefined) throw new Error("Missing row");
  runtime.event({
    node: list,
    kind: "reorder",
    row,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain("a at 2");
  runtime.api.dndList(["b", "a", "c"], {
    onReorder: () => {},
    getReorderAnnouncement: (item: string, to: number) =>
      `${item} at ${to + 1}`,
  });
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("a at 2");
});

test("file-drop callbacks use committed handlers, reset interest, and ignore hidden or unmounted targets", () => {
  const runtime = realm(script);
  const first: unknown[] = [],
    latest: unknown[] = [];
  const props = {
    onFileDrop: (event: unknown) => first.push(event),
    dropStyle: { paddingTop: 3 },
    style: { padding: 2 },
  };
  runtime.api.dndView(props);
  runtime.drain();
  const before = runtime.batches.length;
  runtime.api.dndView({
    ...props,
    onFileDrop: (event: unknown) => latest.push(event),
    dropStyle: { paddingTop: 3 },
    style: { padding: 2 },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before);
  const event = {
    node: 65536,
    kind: "drop_files" as const,
    x: 0,
    y: 0,
    files: [],
    total: 1,
    priority: "discrete" as const,
  };
  runtime.event(event);
  expect(first).toEqual([]);
  expect(latest).toHaveLength(1);
  runtime.api.dndView({ ...props, hidden: true });
  runtime.drain();
  runtime.event(event);
  expect(first).toEqual([]);
  runtime.api.dndView({});
  runtime.drain();
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: {
      style: "reset",
      drop: "reset",
      drop_style: "reset",
      hidden: { set: false },
    },
  });
  runtime.event(event);
  expect(latest).toHaveLength(1);
  runtime.api.unmount();
  runtime.drain();
  runtime.event(event);
  expect(latest).toHaveLength(1);
});

test("reorder interest is presence-only and stale row identities cannot move a different item", () => {
  const runtime = realm(script);
  const calls: unknown[] = [];
  const data = ["a", "b", "c"];
  const options = { onReorder: (info: unknown) => calls.push(info) };
  runtime.api.dndList(data, options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[0];
  if (row === undefined) throw new Error("Missing row");
  const before = runtime.batches.length;
  runtime.api.dndList(data, { ...options });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before);
  const event = {
    node: list,
    kind: "reorder" as const,
    row,
    from: 0,
    to: 2,
    input: "pointer" as const,
    priority: "discrete" as const,
  };
  runtime.event(event);
  expect(calls).toEqual([{ from: 0, to: 2, item: "a", input: "pointer" }]);
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  runtime.event(event);
  expect(calls).toHaveLength(1);
  runtime.event({ ...event, row: rows[1] ?? 0 });
  expect(calls).toHaveLength(2);
  runtime.api.dndList(["b", "c"], options);
  runtime.drain();
  runtime.event(event);
  expect(calls).toHaveLength(2);
  runtime.api.dndList(["b", "c"]);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain(
    '"reorder":true',
  );
});

test("windowed List mounts four ascending runs and deduplicates drag, focus and sticky pins", () => {
  const runtime = realm(script);
  const data = Array.from({ length: 30 }, (_, index) => String(index));
  runtime.api.dndList(data, {
    windowed: true,
    initialNumToRender: 2,
    stickyHeaderIndices: [5],
  });
  runtime.drain();
  const request = (drag: number | null, focus: number | null = 2) => {
    runtime.event({
      node: 65536,
      kind: "list_range",
      revision: 1,
      start: 10,
      end: 12,
      focus,
      drag,
      priority: "continuous",
    });
    runtime.drain();
  };
  request(20);
  const runs = () =>
    runtime.batches.at(-1)?.ops.find((op) => op.op === "list_rows");
  expect(runs()).toMatchObject({
    mounted: [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
      { start: 10, count: 2 },
      { start: 20, count: 1 },
    ],
  });
  request(5);
  expect(runs()).toMatchObject({
    mounted: [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
      { start: 10, count: 2 },
    ],
  });
  request(11, 5);
  expect(runs()).toMatchObject({
    mounted: [
      { start: 5, count: 1 },
      { start: 10, count: 2 },
    ],
  });
  const before = runtime.batches.length;
  request(30);
  expect(runtime.batches).toHaveLength(before);
  request(null);
  expect(runs()).toMatchObject({
    mounted: [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
      { start: 10, count: 2 },
    ],
  });
});

test("pointer moves and rejected keyboard moves announce nothing; accepted keyboard moves use default text", () => {
  const runtime = realm(script);
  const data = ["a", "b", "c"];
  const options = { onReorder: () => {} };
  runtime.api.dndList(data, options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[0];
  if (row === undefined) throw new Error("Missing row");
  const event = {
    node: list,
    kind: "reorder" as const,
    row,
    from: 0,
    to: 2,
    input: "pointer" as const,
    priority: "discrete" as const,
  };
  runtime.event(event);
  runtime.api.dndList(["b", "c", "a"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain(
    "Moved to position",
  );
  runtime.event({ ...event, from: 2, to: 1, input: "keyboard" });
  runtime.api.dndList(["b", "c", "a"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain(
    "Moved to position",
  );
  runtime.event({ ...event, from: 2, to: 1, input: "keyboard" });
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Moved to position 2 of 3",
  );
});

test.each([
  { from: 0, to: 2, next: ["hidden", "b", "a"] },
  { from: 2, to: 0, next: ["b", "a", "hidden"] },
])(
  "keyboard move $from → $to across a hidden row announces the accepted destination",
  ({ from, to, next }) => {
    const runtime = realm(script);
    const options = { onReorder: () => {} };
    runtime.api.dndHiddenList(["a", "hidden", "b"], options);
    runtime.drain();
    const { list, rows } = listDeclaration(runtime);
    const row = rows[from];
    if (row === undefined) throw new Error("Missing source row");
    runtime.event({
      node: list,
      kind: "reorder",
      row,
      from,
      to,
      input: "keyboard",
      priority: "discrete",
    });
    const before = runtime.batches.length;
    runtime.api.dndHiddenList(next, options);
    runtime.drain();
    expect(JSON.stringify(runtime.batches.slice(before))).toContain(
      `Moved to position ${to + 1} of 3`,
    );
  },
);

test.each([
  { from: 0, to: 2 },
  { from: 2, to: 0 },
])("keyboard move $from → $to rejects a non-adjacent swap", ({ from, to }) => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndHiddenList(["a", "hidden", "b"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[from];
  if (row === undefined) throw new Error("Missing source row");
  runtime.event({
    node: list,
    kind: "reorder",
    row,
    from,
    to,
    input: "keyboard",
    priority: "discrete",
  });
  const before = runtime.batches.length;
  // A swap puts the source at `to`, but does not shift the destination neighbour.
  runtime.api.dndHiddenList(["b", "hidden", "a"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
    "Moved to position",
  );
});

test("Pressable forwards file declarations and a drop style alone declares no interest", () => {
  const runtime = realm(script);
  const files: unknown[] = [];
  runtime.api.pressable({
    onFileDrop: (event: unknown) => files.push(event),
    dropStyle: { opacity: 0.5 },
  });
  runtime.drain();
  const target = runtime.batches[0]?.ops.find((op) => op.op === "create");
  expect(target?.op === "create" && target.kind).toMatchObject({
    view: { drop: { files: true }, drop_style: { opacity: 0.5 } },
  });
  runtime.event({
    node: 65536,
    kind: "drop_files",
    x: 1,
    y: 2,
    files: [],
    total: 3,
    priority: "discrete",
  });
  expect(files).toHaveLength(1);
  runtime.api.pressable({ dropStyle: { opacity: 0.5 } });
  runtime.drain();
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { drop: "reset" },
  });
});

test("reorder hints follow the axis and preserve application hints without adding focus", () => {
  const runtime = realm(script);
  runtime.api.dndList(["a", "b"], {
    onReorder: () => {},
    horizontal: true,
    getItemAccessibility: (item: string) =>
      item === "a" ? { accessibilityHint: "Move this entry" } : {},
  });
  runtime.drain();
  const declarations = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.kind.view] : [],
  );
  expect(declarations?.[1]).toMatchObject({
    accessibility: { hint: "Move this entry" },
  });
  expect(declarations?.[2]).toMatchObject({
    accessibility: { hint: "Option-Left or Option-Right to move" },
  });
  expect(declarations?.[1]).not.toHaveProperty("focusable");
  expect(declarations?.[2]).not.toHaveProperty("focusable");
});

test("review_repeated_keyboard_destination_announces_each_accepted_move", () => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const send = (row: number | undefined) =>
    runtime.event({
      node: list,
      kind: "reorder",
      row: row ?? 0,
      from: 1,
      to: 0,
      input: "keyboard",
      priority: "discrete",
    });
  send(rows[1]);
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Moved to position 1 of 3",
  );
  const before = runtime.batches.length;
  send(rows[0]);
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).toContain(
    "Moved to position 1 of 3",
  );
});

test("review_rejected_keyboard_move_does_not_announce_a_later_prepend", () => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  runtime.event({
    node: list,
    kind: "reorder",
    row: rows[0] ?? 0,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  // Handler rejected the move. Later an independent data update prepends a row.
  const before = runtime.batches.length;
  runtime.api.dndList(["x", "a", "b", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
    "Moved to position",
  );
});

test("accepted keyboard moves replace only the status node; pointer and idle commits preserve it", () => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  const initial = ["a", "b", "c"];
  runtime.api.dndList(initial, options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const status = runtime.batches[0]?.ops.find(
    (op) =>
      op.op === "create" &&
      "view" in op.kind &&
      op.kind.view.accessibility?.live === "polite",
  );
  if (status?.op !== "create") throw new Error("Missing status node");
  let statusId = status.id;
  const move = (row: number | undefined, input: "pointer" | "keyboard") => {
    const beforeEvent = runtime.batches.length;
    runtime.event({
      node: list,
      kind: "reorder",
      row: row ?? 0,
      from: 1,
      to: 0,
      input,
      priority: "discrete",
    });
    runtime.drain();
    expect(runtime.batches).toHaveLength(beforeEvent);
  };
  for (const [row, data] of [
    [rows[1], ["b", "a", "c"]],
    [rows[0], initial],
  ] as const) {
    move(row, "keyboard");
    const before = runtime.batches.length;
    runtime.api.dndList(data, options);
    runtime.drain();
    expect(runtime.batches).toHaveLength(before + 1);
    const operations = runtime.batches.at(-1)?.ops ?? [];
    const created = operations.filter((op) => op.op === "create");
    expect(created).toHaveLength(1);
    const freshStatus = created[0];
    if (freshStatus?.op !== "create") throw new Error("Missing fresh status");
    expect(freshStatus.id).not.toBe(statusId);
    expect(freshStatus.kind).toEqual({
      view: {
        style: { width: { points: 0 }, height: { points: 0 } },
        accessibility: {
          live: "polite",
          value: { text: "Moved to position 1 of 3" },
        },
      },
    });
    expect(operations.filter((op) => op.op === "destroy")).toEqual([
      { op: "destroy", id: statusId },
    ]);
    expect(operations.filter((op) => op.op === "patch")).toEqual([]);
    expect(operations).toContainEqual({
      op: "remove",
      parent: 0,
      child: statusId,
    });
    expect(operations).toContainEqual({
      op: "append",
      parent: 0,
      child: freshStatus.id,
    });
    expect(operations).toHaveLength(6);
    statusId = freshStatus.id;
    runtime.api.dndList([...data], options);
    runtime.drain();
    expect(runtime.batches).toHaveLength(before + 1);
  }
  move(rows[1], "pointer");
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  expect(runtime.batches.at(-1)?.ops.map((op) => op.op)).toEqual([
    "remove",
    "insert",
  ]);
});

test.each([
  ["swap elsewhere", ["a", "b", "d", "c"]],
  ["same-count shift", ["x", "a", "b", "c"]],
])(
  "a rejected handler drops its pending move on an unrelated %s",
  (_, nextData) => {
    const runtime = realm(script);
    const announcements: string[] = [];
    const options = {
      onReorder: () => {},
      getReorderAnnouncement: (item: string) => {
        announcements.push(item);
        return `Moved ${item}`;
      },
    };
    runtime.api.dndList(["a", "b", "c", "d"], options);
    runtime.drain();
    const { list, rows } = listDeclaration(runtime);
    runtime.event({
      node: list,
      kind: "reorder",
      row: rows[1] ?? 0,
      from: 1,
      to: 2,
      input: "keyboard",
      priority: "discrete",
    });
    runtime.drain();
    const before = runtime.batches.length;
    runtime.api.dndList(nextData, options);
    runtime.drain();
    // Even a later snapshot matching the original swap cannot revive the request.
    runtime.api.dndList(["a", "c", "b", "d"], options);
    runtime.drain();
    expect(announcements).toEqual([]);
    expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
      "Moved",
    );
  },
);

test.each(["pointer", "keyboard"] as const)(
  "a newer %s request replaces the pending keyboard move",
  (input) => {
    const runtime = realm(script);
    const options = { onReorder: () => {} };
    runtime.api.dndList(["a", "b", "c", "d"], options);
    runtime.drain();
    const { list, rows } = listDeclaration(runtime);
    runtime.event({
      node: list,
      kind: "reorder",
      row: rows[0] ?? 0,
      from: 0,
      to: 1,
      input: "keyboard",
      priority: "discrete",
    });
    runtime.event({
      node: list,
      kind: "reorder",
      row: rows[2] ?? 0,
      from: 2,
      to: 3,
      input,
      priority: "discrete",
    });
    const before = runtime.batches.length;
    runtime.api.dndList(["b", "a", "c", "d"], options);
    runtime.drain();
    expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
      "Moved to position",
    );
  },
);

test.each([
  ["b", "a"],
  ["b", "a", "c", "x"],
])("a keyboard swap with changed count is rejected: %j", (...data) => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  runtime.event({
    node: list,
    kind: "reorder",
    row: rows[0] ?? 0,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  const before = runtime.batches.length;
  runtime.api.dndList(data, options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
    "Moved to position",
  );
});

scenario("text-line-limit", (runtime) => {
  runtime.api.textLines({ numberOfLines: 1, ellipsizeMode: "middle" });
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { text: { number_of_lines: 1, ellipsize_mode: "middle" } },
  });
  expect(runtime.batches[0]?.ops[1]).toMatchObject({
    kind: { text: { number_of_lines: 2, ellipsize_mode: "head" } },
  });
  runtime.api.textLines({ numberOfLines: 1, ellipsizeMode: "middle" });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.textLines({ numberOfLines: 3, ellipsizeMode: "clip" });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { number_of_lines: { set: 3 }, ellipsize_mode: { set: "clip" } },
    },
  ]);
  runtime.api.textLines({});
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { number_of_lines: "reset", ellipsize_mode: "reset" },
    },
  ]);
});

for (const props of [
  ...[0, -1, 1.5, 65536, Infinity, NaN, "1", null].map((numberOfLines) => ({
    numberOfLines,
  })),
  ...["Tail", "invalid", 1, null].map((ellipsizeMode) => ({ ellipsizeMode })),
])
  test(`Text line props reject ${JSON.stringify(props)}`, () => {
    const runtime = realm(script);
    runtime.api.textLines(props);
    runtime.drain();
    expect(runtime.batches).toEqual([]);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
  });

scenario("window-drag-wire", (app) => {
  app.api.dndView({ windowDrag: true });
  app.drain();
  expect(app.batches[0]?.ops).toContainEqual({
    op: "create",
    id: 65536,
    kind: { view: { window_drag: true } },
  });
  const mounted = app.batches.length;
  app.api.dndView({ windowDrag: true });
  app.drain();
  expect(app.batches).toHaveLength(mounted);
  app.api.dndView({});
  app.drain();
  expect(app.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { window_drag: "reset" },
  });
  app.api.dndView({ windowDrag: true });
  app.drain();
  expect(app.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { window_drag: { set: true } },
  });
});

test("literal combobox links emit create, set, reset and no equal patch", () => {
  const runtime = realm(script);
  runtime.api.input({ combobox: {} });
  runtime.drain();
  expect(runtime.batches[0]?.ops).toContainEqual(
    expect.objectContaining({
      op: "create",
      kind: { text_input: { combobox: {}, focusable: true } },
    }),
  );
  runtime.api.input({ combobox: {} });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.input({ combobox: { list: 65536, button: 65537 } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { combobox: { set: { list: 65536, button: 65537 } } },
    },
  ]);
  runtime.api.input({ combobox: { button: 65537, list: 65536 } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.input({});
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { combobox: "reset" } },
  ]);
  expect(runtime.errors).toEqual([]);
});
