import { expect, test } from "vitest";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Event } from "./protocol.js";
import { PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import {
  compile,
  createRealm,
  type RealmOptions,
} from "./realm.test-helper.js";

/**
 * The renderer test app: one bundle exercising every host component through the real
 * reconciler and op emitter, the schema-checking realm it runs in, and golden
 * scenarios over it. renderer.test.ts and the topic files split from it share it.
 * Dev-only: nothing in the package entry reaches this file.
 */

const source = `import React, {useState, Suspense, StrictMode, Activity} from 'react';
import {createRoot, View, Text, ScrollView, Pressable, List, TextInput, Image} from './src/index.ts';
import Reconciler from 'react-reconciler';
import {ConcurrentRoot} from 'react-reconciler/constants.js';
import {createHostConfig} from './src/host-config.ts';
import {createEmitter} from './src/op-emitter.ts';
let windowRuntime;
function windowRenderer(){
 if(windowRuntime) return windowRuntime;
 const emitter=createEmitter(globalThis.__dekto,error=>{throw error},()=>false);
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
/** The renderer test app, a development bundle. */
export const rendererScript = await compile(source);

/** What the renderer test app exposes as `globalThis.api`. */
export type RendererApi = {
  dndView(props: Record<string, unknown>): void;
  dndList(data: readonly string[], options?: Record<string, unknown>): void;
  dndHiddenList(
    data: readonly string[],
    options?: Record<string, unknown>,
  ): void;
  selectable(value?: boolean): void;
  windowList(
    values: (string | { id: string; label: string })[],
    options?: {
      windowed?: boolean;
      initialNumToRender?: number;
      initialScrollIndex?: number;
      stickToEnd?: boolean;
    },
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

/**
 * Runs `code` (the renderer test app) in a realm without `Intl` whose host checks the
 * startup acknowledgement and validates every batch against the wire schema before
 * recording it; `failCommit` makes `commit` throw after validating.
 */
export function rendererRealm(
  code: string,
  options: Pick<RealmOptions, "version" | "roots"> & {
    failCommit?: boolean;
  } = {},
) {
  const { failCommit, ...startup } = options;
  let acknowledged = false;
  const realm = createRealm(code, {
    ...startup,
    omitGlobals: ["Intl"],
    trackMissing: true,
    services: (records) => ({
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
        if (failCommit) throw new Error("decode failure");
        records.batches.push(snapshot);
      },
    }),
  });
  return {
    api: realm.globals.api as RendererApi,
    batches: realm.batches,
    errors: realm.errors,
    caught: realm.caught,
    warnings: realm.warnings,
    missing: realm.missing,
    drain: realm.drain,
    event(event: Event) {
      realm.deliver(event);
    },
    press(node: number) {
      realm.deliver({ node, kind: "press", priority: "discrete" });
    },
    fatal() {
      realm.fatal({ kind: "decode", message: "failed" });
    },
  };
}

/** A renderer test app session. */
export type RendererRuntime = ReturnType<typeof rendererRealm>;

/**
 * Registers test `name`: runs `run` against a fresh session of the renderer test app,
 * then expects its batches to equal the reconciler golden `name`.
 */
export function rendererScenario(
  name: string,
  run: (runtime: RendererRuntime) => void,
) {
  test(name, () => {
    const runtime = rendererRealm(rendererScript);
    run(runtime);
    expectGolden(name, runtime.batches);
  });
}
