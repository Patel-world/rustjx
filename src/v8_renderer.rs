use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, Once, OnceLock, RwLock, mpsc},
    thread,
};

use serde::Serialize;

use crate::{RenderError, RenderedPage};

type Job = Box<dyn FnOnce(&mut Runtime) + Send>;

pub(crate) struct Pool(mpsc::Sender<Job>);

impl Pool {
    pub(crate) fn new(bundle: &'static str, count: usize) -> io::Result<Self> {
        Self::start(bundle, count, Runtime::new)
    }

    pub(crate) fn from_snapshot(bundle: &'static str, count: usize) -> io::Result<Self> {
        Self::start(bundle, count, Runtime::from_snapshot)
    }

    fn start(
        bundle: &'static str,
        count: usize,
        initialize: fn(&str) -> Result<Runtime, RenderError>,
    ) -> io::Result<Self> {
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected at least one V8 worker",
            ));
        }
        // Page submission permits bound the number of outstanding jobs. Dropping
        // the site's sender wakes the workers and releases their thread-owned isolates.
        let (send, receive) = mpsc::channel::<Job>();
        let receive = Arc::new(Mutex::new(receive));
        for n in 0..count {
            let receive = receive.clone();
            let (started, status) = mpsc::sync_channel(0);
            thread::Builder::new()
                .name(format!("rustjx-v8-{n}"))
                .stack_size(crate::SSR_STACK_SIZE)
                .spawn(move || {
                    let mut runtime = match initialize(bundle) {
                        Ok(runtime) => runtime,
                        Err(error) => {
                            let _ = started.send(Err(io::Error::other(error)));
                            return;
                        }
                    };
                    if started.send(Ok(())).is_err() {
                        return;
                    }
                    loop {
                        let next = receive.lock().unwrap().recv();
                        let Ok(job) = next else { break };
                        // A user-provided serializer can panic. Dropping its
                        // response channel fails only that request.
                        let _ = catch_unwind(AssertUnwindSafe(|| job(&mut runtime)));
                    }
                })?;
            status.recv().map_err(io::Error::other)??;
        }
        Ok(Self(send))
    }

    pub(crate) fn submit(&self, job: impl FnOnce(&mut Runtime) + Send + 'static) -> io::Result<()> {
        self.0
            .send(Box::new(job))
            .map_err(|_| io::Error::other("V8 workers stopped"))
    }
}

pub(crate) struct Runtime {
    // Drop the persistent handle before disposing its isolate.
    script: Option<v8::Global<v8::UnboundScript>>,
    isolate: v8::OwnedIsolate,
}

// V8 serializes and restores startup data in the process-wide default isolate
// group. A snapshot creator must not overlap another isolate startup.
static ISOLATE_STARTUP: RwLock<()> = RwLock::new(());

// The default platform queues foreground tasks per isolate, such as the steps
// of incremental marking. They run only when the embedder pumps them.
static PLATFORM: OnceLock<v8::SharedRef<v8::Platform>> = OnceLock::new();

#[cfg(feature = "handlers")]
pub(crate) fn handler_isolate() -> v8::OwnedIsolate {
    Runtime::initialize_v8();
    let _startup = ISOLATE_STARTUP.read().unwrap_or_else(|e| e.into_inner());
    v8::Isolate::new(Default::default())
}

impl Runtime {
    fn initialize_v8() {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            let platform =
                PLATFORM.get_or_init(|| v8::new_default_platform(1, false).make_shared());
            v8::V8::initialize_platform(platform.clone());
            v8::V8::initialize();
        });
    }

    pub(crate) fn new(bundle: &str) -> Result<Self, RenderError> {
        Self::initialize_v8();
        let mut isolate = {
            let _startup = ISOLATE_STARTUP.read().unwrap_or_else(|e| e.into_inner());
            v8::Isolate::new(Default::default())
        };
        let script = {
            v8::scope!(let scope, &mut isolate);
            let context = v8::Context::new(scope, Default::default());
            let scope = &mut v8::ContextScope::new(scope, context);
            v8::tc_scope!(let tc, scope);
            let source = v8::String::new(tc, bundle).ok_or_else(|| {
                RenderError::Bundle("server bundle exceeds V8 string limit".into())
            })?;
            let mut source = v8::script_compiler::Source::new(source, None);
            let script = v8::script_compiler::compile_unbound_script(
                tc,
                &mut source,
                v8::script_compiler::CompileOptions::EagerCompile,
                v8::script_compiler::NoCacheReason::NoReason,
            )
            .ok_or_else(|| {
                RenderError::Bundle(
                    tc.message()
                        .map(|m| m.get(tc).to_rust_string_lossy(tc))
                        .unwrap_or_else(|| "could not compile server bundle".into()),
                )
            })?;
            v8::Global::new(tc, script)
        };
        Ok(Self {
            script: Some(script),
            isolate,
        })
    }

    fn from_snapshot(bundle: &str) -> Result<Self, RenderError> {
        Self::initialize_v8();
        let _startup = ISOLATE_STARTUP.write().unwrap_or_else(|e| e.into_inner());
        let mut creator = v8::Isolate::snapshot_creator(None, None);
        let initialized = {
            v8::scope!(let scope, &mut creator);
            let context = v8::Context::new(scope, Default::default());
            let scope = &mut v8::ContextScope::new(scope, context);
            v8::tc_scope!(let tc, scope);
            let result = (|| {
                let source =
                    v8::String::new(tc, bundle).ok_or("server bundle exceeds V8 string limit")?;
                let script = v8::Script::compile(tc, source, None)
                    .ok_or("could not compile server bundle")?;
                script.run(tc).ok_or("could not initialize server bundle")?;
                let key = v8::String::new(tc, "rustjxRender").unwrap();
                let render = context
                    .global(tc)
                    .get(tc, key.into())
                    .ok_or("could not read rustjxRender")?;
                v8::Local::<v8::Function>::try_from(render)
                    .map_err(|_| "missing rustjxRender function")?;
                Ok(())
            })()
            .map_err(|reason: &str| {
                RenderError::Bundle(
                    tc.message()
                        .map(|m| m.get(tc).to_rust_string_lossy(tc))
                        .unwrap_or_else(|| reason.to_owned()),
                )
            });
            // A snapshot creator must always be consumed by create_blob, including
            // after a script exception. Discard partially initialized application state.
            let template = if result.is_ok() {
                context
            } else {
                v8::Context::new(tc, Default::default())
            };
            tc.set_default_context(template);
            result
        };
        let blob = creator.create_blob(v8::FunctionCodeHandling::Keep);
        initialized?;
        let blob =
            blob.ok_or_else(|| RenderError::Bundle("could not snapshot server bundle".into()))?;
        // Each render drops its entire context. Collect these short-lived objects
        // sooner without limiting the old generation used by larger bundles.
        const SNAPSHOT_YOUNG_GENERATION_BYTES: usize = 48 * 1024 * 1024;
        let params = v8::Isolate::create_params()
            .snapshot_blob(blob)
            .set_max_young_generation_size_in_bytes(SNAPSHOT_YOUNG_GENERATION_BYTES);
        let isolate = v8::Isolate::new(params);
        Ok(Self {
            script: None,
            isolate,
        })
    }

    pub(crate) fn render(&mut self, props: &impl Serialize) -> Result<RenderedPage, RenderError> {
        let json = serde_json::to_string(&serde_json::to_value(props)?)?;
        let result = self.render_in_context(json);
        // All request handles have left scope, even when JavaScript threw.
        // This top-level context is never reused by the next render.
        self.isolate
            .context_disposed_notification(v8::ContextDependants::NoDependants);
        self.run_pending_tasks();
        result
    }

    /// Run the foreground tasks V8 posted during the render, such as garbage
    /// collection steps, without waiting for new ones.
    fn run_pending_tasks(&mut self) {
        if let Some(platform) = PLATFORM.get() {
            while v8::Platform::pump_message_loop(platform, &self.isolate, false) {}
        }
    }

    fn render_in_context(&mut self, json: String) -> Result<RenderedPage, RenderError> {
        v8::scope!(let scope, &mut self.isolate);
        let context = v8::Context::new(scope, Default::default());
        let scope = &mut v8::ContextScope::new(scope, context);
        v8::tc_scope!(let tc, scope);
        let script = self
            .script
            .as_ref()
            .map(|script| v8::Local::new(tc, script).bind_to_current_context(tc));
        let result = (|| {
            if let Some(script) = script {
                script.run(tc).ok_or("could not initialize server bundle")?;
            }
            let name =
                v8::String::new(tc, "rustjxRender").ok_or("could not allocate function name")?;
            let value = context
                .global(tc)
                .get(tc, name.into())
                .ok_or("could not read rustjxRender")?;
            let function = v8::Local::<v8::Function>::try_from(value)
                .map_err(|_| "missing rustjxRender function")?;
            let json_string = v8::String::new(tc, &json).ok_or("props exceed V8 string limit")?;
            let argument = v8::json::parse(tc, json_string).ok_or("could not read page props")?;
            let receiver = v8::undefined(tc).into();
            let output = function
                .call(tc, receiver, &[argument])
                .ok_or("rustjxRender failed")?;
            v8::Local::<v8::String>::try_from(output)
                .map(|s| s.to_rust_string_lossy(tc))
                .map_err(|_| "rustjxRender must return a string")
        })();
        let html = result.map_err(|reason| {
            RenderError::Bundle(
                tc.message()
                    .map(|m| m.get(tc).to_rust_string_lossy(tc))
                    .unwrap_or_else(|| String::from(reason)),
            )
        })?;
        Ok(RenderedPage {
            html,
            props_json: json.replace('<', "\\u003c"),
        })
    }
}
