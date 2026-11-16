//! Repeatable measurements; the private decoder is compiled into this target only.
#[path = "../src/decode.rs"]
mod decode;
use rquickjs::{Context, Runtime, Value};
use std::{error::Error, sync::mpsc, time::Instant};
use tansy_core::{Event, EventKind, NodeId, PROTOCOL_VERSION, Startup};
use tansy_js::{Limits, Options, Output, spawn};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[allow(clippy::unwrap_used)]
// The constant native root zero is valid.
fn options(source: String) -> Options {
    Options {
        source,
        name: "bench.js".into(),
        startup: Startup {
            version: PROTOCOL_VERSION,
            roots: vec![tansy_core::NodeId::new(0).unwrap()],
            environment: tansy_core::EnvironmentSnapshot {
                root: tansy_core::NodeId::new(0).unwrap(),
                revision: 0,
                color_scheme: None,
                titlebar: tansy_core::Titlebar::default(),
                locale: std::sync::Arc::new(tansy_core::Locale::en_us()),
                window: tansy_core::WindowDimensions {
                    width: 640.0,
                    height: 480.0,
                    scale: 1.0,
                    font_scale: 1.0,
                },
            },
        },
        limits: Limits::default(),
    }
}
fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples.get(samples.len() / 2).copied().unwrap_or_default()
}
fn ready(receiver: &mpsc::Receiver<Output>) -> Result<()> {
    loop {
        if matches!(receiver.recv()?, Output::Ready) {
            return Ok(());
        }
    }
}
fn expression(count: usize) -> String {
    if count == 0 {
        format!("({{version:{PROTOCOL_VERSION},ops:[{{op:'text',id:65536,text:'1'}}]}})")
    } else {
        format!(
            "(()=>{{const ops=[];for(let index=0;index<{count};index++){{const id=65536+index;ops.push({{op:'create',id,kind:{{view:{{style:{{gap:2,width:{{points:20}}}}}}}}}},{{op:'append',parent:0,child:id}})}}return {{version:{PROTOCOL_VERSION},ops}}}})()"
        )
    }
}
fn measurements() -> Result<()> {
    let mut cold = Vec::new();
    for _ in 0..31 {
        let (sender, receiver) = mpsc::channel();
        let start = Instant::now();
        let handle = spawn(options(String::new()), move |output| {
            let _ = sender.send(output);
        })?;
        ready(&receiver)?;
        cold.push(start.elapsed().as_secs_f64() * 1000.0);
        handle.shutdown();
        handle.join()?;
    }
    println!("cold_ms={:.6} samples=31", median(cold));
    for count in [0, 2000, 20000] {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        context.with(|ctx| -> Result<()> {
            let keys = decode::Keys::new(&ctx)?;
            let _ = decode::acknowledgement(
                ctx.eval(format!("({{version:{PROTOCOL_VERSION}}})"))?,
                &keys,
            )?;
            let value: Value = ctx.eval(expression(count))?;
            ctx.globals().set("retainedBatch", value.clone())?;
            std::hint::black_box(decode::batch(value.clone(), &keys)?);
            let mut strict = Vec::new();
            let mut loose = Vec::new();
            let repeats = if count == 0 { 1000 } else { 1 };
            for sample in 0..41 {
                let start = Instant::now();
                for _ in 0..repeats {
                    std::hint::black_box(decode::benchmark_batch::<true>(value.clone(), &keys)?);
                }
                let elapsed = start.elapsed().as_secs_f64() * 1000.0 / f64::from(repeats);
                let start = Instant::now();
                for _ in 0..repeats {
                    std::hint::black_box(decode::benchmark_batch::<false>(value.clone(), &keys)?);
                }
                let unchecked = start.elapsed().as_secs_f64() * 1000.0 / f64::from(repeats);
                if sample >= 10 {
                    strict.push(elapsed);
                    loose.push(unchecked);
                }
            }
            println!(
                "nodes={count} decode_ms={:.6} unchecked_ms={:.6} samples=31",
                median(strict),
                median(loose)
            );
            Ok(())
        })?;
        println!(
            "nodes={count} engine_used_bytes={} engine_malloc_bytes={}",
            runtime.memory_usage().memory_used_size,
            runtime.memory_usage().malloc_size
        );
        let (sender, receiver) = mpsc::channel();
        let handle = spawn(
            options(format!(
                "__tansy.acknowledge({{version:{PROTOCOL_VERSION}}});const batch={};for(let index=0;index<41;index++){{const start=performance.now();__tansy.commit(batch);console.log(performance.now()-start)}}",
                expression(count)
            )),
            move |output| {
                if !matches!(output, Output::Batch(_)) {
                    let _ = sender.send(output);
                }
            },
        )?;
        let mut total = Vec::new();
        loop {
            match receiver.recv()? {
                Output::Ready => break,
                Output::Console { text, .. } => total.push(text.parse::<f64>()?),
                Output::Exception { message, .. } => return Err(message.into()),
                _ => {}
            }
        }
        handle.shutdown();
        handle.join()?;
        println!(
            "nodes={count} total_ms={:.6} samples=31",
            median(total.into_iter().skip(10).collect())
        );
    }
    event_and_timers()?;
    alert_decode()?;
    Ok(())
}

fn event_and_timers() -> Result<()> {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(
        options("__tansy.listen({event(){console.log('event')},fatal(){}})".into()),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    ready(&receiver)?;
    let mut events = Vec::new();
    for _ in 0..101 {
        let start = Instant::now();
        handle.event(Event {
            node: NodeId::new(65536)?,
            kind: EventKind::Press,
        })?;
        let _ = receiver.recv()?;
        events.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    handle.shutdown();
    handle.join()?;
    println!("event_roundtrip_ms={:.6} samples=101", median(events));
    for count in [10_000, 100_000] {
        let mut times = Vec::new();
        for _ in 0..11 {
            let (sender, receiver) = mpsc::channel();
            let handle = spawn(
                options(format!(
                    "const start=performance.now();let fired=0;for(let index=0;index<{count};index++)setTimeout(()=>{{if(++fired==={count})console.log(performance.now()-start)}},0)"
                )),
                move |output| {
                    let _ = sender.send(output);
                },
            )?;
            loop {
                match receiver.recv()? {
                    Output::Console { text, .. } => {
                        times.push(text.parse::<f64>()?);
                        break;
                    }
                    Output::Exception { message, .. } => return Err(message.into()),
                    _ => {}
                }
            }
            handle.shutdown();
            handle.join()?;
        }
        println!(
            "timers={count} schedule_and_fire_ms={:.6} samples=11",
            median(times)
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    if std::env::args().any(|argument| argument == "--profile") {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        return context.with(|ctx| -> Result<()> {
            let keys = decode::Keys::new(&ctx)?;
            let value: Value = ctx.eval(expression(20_000))?;
            println!("profile-ready");
            let start = Instant::now();
            while start.elapsed().as_secs() < 10 {
                std::hint::black_box(decode::batch(value.clone(), &keys)?);
            }
            Ok(())
        });
    }
    measurements()
}

fn alert_decode() -> Result<()> {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| -> Result<()> {
        let keys = decode::Keys::new(&ctx)?;
        let value: Value =
            ctx.eval("({root:0,title:'Title',buttons:[{text:'OK'}],level:'info'})")?;
        let mut samples = Vec::new();
        for _ in 0..31 {
            let start = Instant::now();
            for _ in 0..1000 {
                std::hint::black_box(decode::alert(
                    value.clone(),
                    &keys,
                    tansy_core::AlertRequestId::FIRST,
                )?);
            }
            samples.push(start.elapsed().as_secs_f64() / 1000.0);
        }
        println!("alert_decode_seconds={:.9} samples=31", median(samples));
        Ok(())
    })
}
