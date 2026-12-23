//! Uncaught React errors, with the real reconciler: in development bundles each reaches native
//! as one exception that carries React's component stack; in production bundles as the
//! thrown value itself, after a console line.

use super::*;
use serde_json::{Value as Json, json};

/// Heads React's component stack, which starts with a newline.
const HEADING: &str = "\ncomponent stack:\n";

/// The app's module, in which `body` is the component the app renders.
fn app(body: &str) -> String {
    [
        "import { Component, useState } from 'react';",
        "import { render, Text, View } from '@dekto/core';",
        "class Boundary extends Component<{ children?: unknown }> {",
        "  state = { failed: false };",
        "  static getDerivedStateFromError() { return { failed: true }; }",
        "  render() { return this.state.failed ? <Text>caught</Text> : this.props.children; }",
        "}",
        "function Row({ value }: { value: unknown }) {",
        "  if (value === 2) throw new TypeError(`row ${value}`);",
        "  if (value !== 1) throw value;",
        "  return <Text>row</Text>;",
        "}",
        "let attempts = 0;",
        "function Flaky() {",
        "  if (attempts++ === 0) throw Error('flaky');",
        "  return <Text>steady</Text>;",
        "}",
        &format!("function App() {{ {body} }}"),
        "render(<App />);",
    ]
    .join("\n")
}

/// A bundle with its source map, built for `name`.
struct Bundle {
    name: String,
    script: String,
    map: String,
}

/// Bundles `source` as `src/app.tsx` of the counter example.
fn bundle(source: &str, production: bool, minify: bool) -> Result<Bundle, Box<dyn StdError>> {
    let built: Json = serde_json::from_str(&node(
        "examples/counter",
        r"
        import {build} from 'esbuild';
        import {bundleOptions} from '../../packages/dekto-cli/src/bundler.ts';
        let input=''; for await(const chunk of process.stdin) input+=chunk;
        const {source,production,minify}=JSON.parse(input);
        const name=process.cwd()+'/node_modules/.cache/dekto/dev/run-1/app.1.js';
        const {entryPoints,...options}=bundleOptions({entry:'',outfile:name,production,write:false});
        const result=await build({
          ...options, minify, absWorkingDir:process.cwd(),
          stdin:{contents:source,resolveDir:process.cwd(),sourcefile:'src/app.tsx',loader:'tsx'},
        });
        const text=extension=>result.outputFiles.find(({path})=>path.endsWith(extension)).text;
        console.log(JSON.stringify({name,script:text('.js'),map:text('.map')}));
        ",
        json!({ "source": source, "production": production, "minify": minify })
            .to_string()
            .as_bytes(),
    )?)?;
    let text = |key: &str| {
        built[key]
            .as_str()
            .map(String::from)
            .ok_or("missing output")
    };
    Ok(Bundle {
        name: text("name")?,
        script: text("script")?,
        map: text("map")?,
    })
}

/// One `Output::Exception`.
#[derive(Debug)]
struct Thrown {
    name: Option<String>,
    message: String,
    stack: String,
    rejection: bool,
}

/// Everything one run of an app put out.
struct Run {
    bundle: Bundle,
    outputs: Vec<Output>,
    reason: StopReason,
}

impl Run {
    /// Runs the app until it idles.
    fn of(body: &str, production: bool, minify: bool) -> Result<Self, Box<dyn StdError>> {
        let bundle = bundle(&app(body), production, minify)?;
        let mut config = options(&bundle.script);
        config.name.clone_from(&bundle.name);
        config.limits.memory_bytes = 256 * 1024 * 1024;
        let (outputs, reason) = manual_options(config, vec![])?;
        Ok(Self {
            bundle,
            outputs,
            reason,
        })
    }

    fn development(body: &str) -> Result<Self, Box<dyn StdError>> {
        Self::of(body, false, false)
    }

    fn exceptions(&self) -> Vec<Thrown> {
        self.outputs
            .iter()
            .filter_map(|output| match output {
                Output::Exception {
                    name,
                    message,
                    stack,
                    rejection,
                } => Some(Thrown {
                    name: name.clone(),
                    message: message.clone(),
                    stack: stack.clone(),
                    rejection: *rejection,
                }),
                _ => None,
            })
            .collect()
    }

    /// The exception of a run that must have exactly one.
    fn exception(&self) -> Thrown {
        let mut exceptions = self.exceptions();
        assert_eq!(exceptions.len(), 1, "{:?}", self.outputs);
        exceptions.remove(0)
    }

    /// The console lines without the positions in them, which differ from build to build.
    fn console(&self) -> Vec<String> {
        console_text(&self.outputs)
            .iter()
            .map(|text| {
                text.lines()
                    .map(|line| line.split(" (").next().unwrap())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect()
    }

    fn batches(&self) -> Vec<String> {
        self.outputs
            .iter()
            .filter_map(|output| match output {
                Output::Batch(batch) => Some(format!("{batch:?}")),
                _ => None,
            })
            .collect()
    }
}

const THROWS_ERROR: &str = "return <View><Row value={1} /><Row value={2} /></View>;";

#[test]
fn an_uncaught_error_is_one_exception_with_both_stacks() -> TestResult {
    let run = Run::development(THROWS_ERROR)?;
    let thrown = run.exception();
    assert_eq!(thrown.message, "row 2");
    assert_eq!(thrown.name.as_deref(), Some("TypeError"));
    assert!(!thrown.rejection);
    let (own, components) = thrown.stack.split_once(HEADING).unwrap();
    assert!(own.starts_with("    at Row ("), "{own}");
    assert!(own.contains("    at renderWithHooks ("), "{own}");
    assert!(components.starts_with("    at Row ("), "{components}");
    assert!(components.contains("    at App "), "{components}");
    // Reported once.
    assert!(run.console().is_empty(), "{:?}", run.outputs);
    Ok(())
}

#[test]
fn what_react_itself_does_is_the_same_in_development_and_production() -> TestResult {
    // Mounts, fails in an update, and mounts something else afterwards.
    let body = "
      const [step, setStep] = useState(1);
      globalThis.setStep = setStep;
      return <View>{step === 1 ? <Text>one</Text> : <Row value={Error('update')} />}</View>;
    }
    setTimeout(() => globalThis.setStep(2), 25);
    setTimeout(() => render(<Text>again</Text>), 50);
    function Unused() {";
    let development = Run::development(body)?;
    let production = Run::of(body, true, false)?;
    assert_eq!(development.batches().len(), 3);
    assert_eq!(development.batches(), production.batches());
    let messages = |run: &Run| {
        run.console()
            .iter()
            .map(|text| text.lines().next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(messages(&production), ["Dekto React error Error: update"]);
    assert_eq!(messages(&development), [""; 0]);
    assert_eq!(production.exception().message, "update");
    assert_eq!(development.exception().message, "update");
    Ok(())
}

#[test]
fn caught_and_recovered_errors_are_console_lines_only() -> TestResult {
    for body in [
        "return <Boundary><Row value={Error('bounded')} /></Boundary>;",
        "return <Flaky />;",
    ] {
        let run = Run::development(body)?;
        assert!(run.exceptions().is_empty(), "{body}: {:?}", run.outputs);
        assert_eq!(run.console().len(), 1, "{body}: {:?}", run.outputs);
        assert_eq!(run.batches().len(), 1, "{body}: {:?}", run.outputs);
        assert_eq!(run.reason, StopReason::Shutdown, "{body}");
    }
    Ok(())
}

#[test]
fn values_that_are_no_errors_are_one_exception_with_a_component_stack() -> TestResult {
    for (thrown, expected_name, expected) in [
        ("'text'", "", "text"),
        ("undefined", "", "undefined"),
        ("{ toString() { throw 1; } }", "", "a value without a text"),
        ("Object.freeze(Error('frozen'))", "Error", "frozen"),
        (
            "Object.defineProperty(Error('odd'), 'name', { get() { throw 1; } })",
            "Error",
            "odd",
        ),
    ] {
        let run = Run::development(&format!("return <Row value={{{thrown}}} />;"))?;
        let Thrown {
            name,
            message,
            stack,
            ..
        } = run.exception();
        assert_eq!(name.as_deref(), Some(expected_name), "{thrown}");
        assert_eq!(message, expected);
        assert!(
            stack.contains("\ncomponent stack:\n    at Row ("),
            "{stack}"
        );
    }
    Ok(())
}

#[test]
fn an_error_of_a_session_that_stops_first_is_a_console_line() -> TestResult {
    // The batch that cannot be decoded ends the loop before the rethrowing task.
    let run = Run::development(
        "queueMicrotask(() => { try { globalThis.__dekto.commit(null); } catch {} });
         throw new TypeError('first');",
    )?;
    assert!(run.exceptions().is_empty(), "{:?}", run.outputs);
    assert!(
        matches!(run.reason, StopReason::Decode { .. }),
        "{:?}",
        run.reason
    );
    let console = run.console();
    let messages: Vec<_> = console
        .iter()
        .filter_map(|text| text.lines().next())
        .collect();
    assert_eq!(messages.len(), 2, "{console:?}");
    assert_eq!(messages[0], "Dekto React error TypeError: first");
    assert!(messages[1].starts_with("Dekto rejected a malformed commit"));
    Ok(())
}

#[test]
fn null_is_heap_exhaustion_and_no_exception() -> TestResult {
    let run = Run::development("return <Row value={null} />;")?;
    assert!(run.exceptions().is_empty(), "{:?}", run.outputs);
    assert!(
        matches!(run.reason, StopReason::OutOfMemory { .. }),
        "{:?}",
        run.reason
    );
    Ok(())
}

#[test]
fn production_logs_the_error_and_throws_it_again_as_it_is() -> TestResult {
    let run = Run::of(THROWS_ERROR, true, true)?;
    let thrown = run.exception();
    assert_eq!(thrown.message, "row 2");
    assert_eq!(thrown.name.as_deref(), Some("TypeError"));
    assert!(!thrown.rejection);
    // Its own stack: React's component stack is on the console line only.
    assert!(!thrown.stack.contains(HEADING), "{}", thrown.stack);
    let console = run.console();
    let first = console.iter().filter_map(|text| text.lines().next());
    assert_eq!(
        first.collect::<Vec<_>>(),
        ["Dekto React error TypeError: row 2"]
    );
    Ok(())
}

/// The CLI's text for the exception of `run`.
fn printed_by_the_cli(run: &Run) -> Result<String, Box<dyn StdError>> {
    let Thrown {
        name,
        message,
        stack,
        rejection,
    } = run.exception();
    // As the runner does.
    let message = format!("{}: {message}", name.unwrap());
    node(
        "packages/dekto-cli",
        r"
        import {build} from 'esbuild';
        let input=''; for await(const chunk of process.stdin) input+=chunk;
        const {app,bundle,line}=JSON.parse(input);
        const built=await build({
          stdin:{resolveDir:process.cwd()+'/src',contents:`
            export {AppSources} from './app-sources.js';
            export {BundleMap} from './bundle-map.js';
            export {formatError} from './error-text.js';
            export {mapFailure} from './mapped-error.js';
            export {styleFor} from './terminal.js';
          `},
          bundle:true,write:false,format:'esm',platform:'node',
        });
        const cli=await import('data:text/javascript;base64,'+Buffer.from(built.outputFiles[0].contents).toString('base64'));
        const map=new cli.BundleMap(bundle.name,Buffer.from(bundle.script),bundle.map);
        const error=cli.mapFailure(line,{scripts:new Map([[bundle.name,map]]),sources:new cli.AppSources(app)});
        process.stdout.write(cli.formatError(error,cli.styleFor(false)));
        ",
        json!({
            "app": std::fs::canonicalize(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/counter"))?,
            "bundle": { "name": run.bundle.name, "script": run.bundle.script, "map": run.bundle.map },
            "line": {
                "type": "exception", "session": 1, "message": message, "stack": stack,
                "rejection": rejection, "truncated": false,
            },
        })
        .to_string()
        .as_bytes(),
    )
}

#[test]
fn the_cli_maps_a_real_react_error_to_the_app() -> TestResult {
    let printed = printed_by_the_cli(&Run::development(THROWS_ERROR)?)?;
    assert_eq!(
        printed,
        "\
Uncaught exception: TypeError: row 2

  src/app.tsx:9:47
     8 | function Row({ value }: { value: unknown }) {
  >  9 |   if (value === 2) throw new TypeError(`row ${value}`);
       |                                               ^
    10 |   if (value !== 1) throw value;

    at Row (src/app.tsx:9:47)
    … 9 framework frames

  React component stack:
    at Row (src/app.tsx:8:1)
    at View
    at View
    at App"
    );
    Ok(())
}

#[test]
fn minified_react_frames_map_too() -> TestResult {
    let run = Run::of(THROWS_ERROR, false, true)?;
    assert!(!run.exception().stack.contains("renderWithHooks"));
    let printed = printed_by_the_cli(&run)?;
    let mut places = printed.lines().filter_map(|line| {
        let (_, place) = line.strip_prefix("    at ")?.split_once(" (")?;
        Some(place)
    });
    assert_eq!(places.next(), Some("src/app.tsx:9:47)"), "{printed}");
    assert_eq!(places.next(), Some("src/app.tsx:8:1)"), "{printed}");
    assert!(printed.contains("    … 9 framework frames\n"), "{printed}");
    Ok(())
}
