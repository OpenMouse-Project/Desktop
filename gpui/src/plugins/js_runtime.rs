//! Sandboxed, event-driven QuickJS runtime for community Marketplace plugins.
//!
//! Each enabled community plugin runs on its own lightweight worker thread with
//! a capped QuickJS heap (8 MiB) and zero idle polling. Disabled plugins hold
//! no thread and no JS runtime.

use std::any::Any;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};

use rquickjs::{Context, Function, Object, Runtime};

use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission, PluginStatus,
};

const JS_MEMORY_LIMIT: usize = 8 * 1024 * 1024;
const JS_STACK_LIMIT: usize = 512 * 1024;

#[derive(Debug)]
struct SharedState {
    status: PluginStatus,
    last_error: Option<String>,
    detail_note: Option<String>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            status: PluginStatus::Off,
            last_error: None,
            detail_note: None,
        }
    }
}

enum JsCmd {
    StateChanged(String),
    ConfigChanged { config_json: String, state_json: String },
    Disable,
}

/// A community plugin loaded from `<config_dir>/openmouse/plugins/<id>/`.
pub struct JsPlugin {
    manifest: PluginManifest,
    dir: PathBuf,
    source: String,
    shared: Arc<Mutex<SharedState>>,
    tx: Option<mpsc::Sender<JsCmd>>,
    allow_device_read: bool,
    allow_game_read: bool,
}

impl JsPlugin {
    pub fn new(manifest: PluginManifest, dir: PathBuf, source: String) -> Self {
        let allow_device_read = manifest.permissions.contains(&PluginPermission::DeviceRead);
        let allow_game_read = manifest.permissions.contains(&PluginPermission::GameRead);
        Self {
            manifest,
            dir,
            source,
            shared: Arc::new(Mutex::new(SharedState::default())),
            tx: None,
            allow_device_read,
            allow_game_read,
        }
    }

    pub fn dir(&self) -> &PathBuf {
        &self.dir
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    fn scoped_state_json(&self, snapshot: &AppSnapshot) -> String {
        let devices = if self.allow_device_read {
            &snapshot.devices[..]
        } else {
            &[]
        };
        let running_game = if self.allow_game_read {
            snapshot.running_game.as_deref()
        } else {
            None
        };
        serde_json::json!({
            "devices": devices,
            "activeMouseKey": if self.allow_device_read { snapshot.active_mouse_key.as_deref() } else { None },
            "openDeviceKey": if self.allow_device_read { snapshot.open_device_key.as_deref() } else { None },
            "runningGame": running_game,
        })
        .to_string()
    }
}

impl Drop for JsPlugin {
    fn drop(&mut self) {
        self.disable();
    }
}

impl Plugin for JsPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    fn status(&self) -> PluginStatus {
        self.shared
            .lock()
            .map(|s| s.status.clone())
            .unwrap_or(PluginStatus::Off)
    }

    fn last_error(&self) -> Option<String> {
        self.shared.lock().ok().and_then(|s| s.last_error.clone())
    }

    fn detail_note(&self) -> Option<String> {
        self.shared.lock().ok().and_then(|s| s.detail_note.clone())
    }

    fn enable(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) -> Result<(), String> {
        self.disable();

        let (tx, rx) = mpsc::channel::<JsCmd>();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let id = self.manifest.id.clone();
        let source = self.source.clone();
        let shared = self.shared.clone();
        let config_json = serde_json::to_string(&config.settings).unwrap_or_else(|_| "{}".into());
        let state_json = self.scoped_state_json(snapshot);

        std::thread::Builder::new()
            .name(format!("plugin-js-{id}"))
            .spawn(move || {
                run_js_worker(id, source, config_json, state_json, shared, rx, init_tx);
            })
            .map_err(|e| format!("Could not start plugin worker: {e}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => {
                self.tx = Some(tx);
                Ok(())
            }
            Ok(Err(err)) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.status = PluginStatus::Error("Failed to start".to_string());
                    s.last_error = Some(err.clone());
                }
                Err(err)
            }
            Err(_) => {
                let err = "Plugin worker exited unexpectedly during startup.".to_string();
                if let Ok(mut s) = self.shared.lock() {
                    s.status = PluginStatus::Error("Failed to start".to_string());
                    s.last_error = Some(err.clone());
                }
                Err(err)
            }
        }
    }

    fn disable(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(JsCmd::Disable);
        }
        if let Ok(mut s) = self.shared.lock() {
            s.status = PluginStatus::Off;
            s.last_error = None;
            s.detail_note = None;
        }
    }

    fn on_config_changed(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) {
        let Some(tx) = &self.tx else {
            return;
        };
        let config_json = serde_json::to_string(&config.settings).unwrap_or_else(|_| "{}".into());
        let state_json = self.scoped_state_json(snapshot);
        let _ = tx.send(JsCmd::ConfigChanged { config_json, state_json });
    }

    fn on_state_changed(&mut self, snapshot: &AppSnapshot) {
        let Some(tx) = &self.tx else {
            return;
        };
        let state_json = self.scoped_state_json(snapshot);
        let _ = tx.send(JsCmd::StateChanged(state_json));
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn describe_js_error(ctx: &rquickjs::Ctx<'_>, err: rquickjs::Error) -> String {
    if matches!(err, rquickjs::Error::Exception) {
        let caught = ctx.catch();
        if let Some(exc) = caught.clone().into_exception() {
            if let Some(msg) = exc.message() {
                return msg;
            }
        }
        if let Ok(s) = caught.get::<String>() {
            return s;
        }
    }
    err.to_string()
}

fn run_js_worker(
    id: String,
    source: String,
    initial_config: String,
    initial_state: String,
    shared: Arc<Mutex<SharedState>>,
    rx: mpsc::Receiver<JsCmd>,
    init_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let Ok(runtime) = Runtime::new() else {
        let _ = init_tx.send(Err("Could not initialize JS runtime.".to_string()));
        return;
    };
    runtime.set_memory_limit(JS_MEMORY_LIMIT);
    runtime.set_max_stack_size(JS_STACK_LIMIT);

    let Ok(context) = Context::full(&runtime) else {
        let _ = init_tx.send(Err("Could not create JS context.".to_string()));
        return;
    };

    let init_result: Result<(), String> = context.with(|ctx| {
        let globals = ctx.globals();
        let host = Object::new(ctx.clone()).map_err(|e| describe_js_error(&ctx, e))?;

        let log_id = id.clone();
        let log_fn = Function::new(ctx.clone(), move |msg: String| {
            crate::logging::log(&format!("[plugin:{log_id}] {msg}"));
        })
        .map_err(|e| describe_js_error(&ctx, e))?;
        host.set("log", log_fn).map_err(|e| describe_js_error(&ctx, e))?;

        let status_shared = shared.clone();
        let status_fn = Function::new(ctx.clone(), move |kind: String, text: String| {
            if let Ok(mut s) = status_shared.lock() {
                s.status = match kind.to_ascii_lowercase().as_str() {
                    "waiting" => PluginStatus::Waiting(text),
                    "error" => PluginStatus::Error(text),
                    _ => PluginStatus::Running(text),
                };
            }
        })
        .map_err(|e| describe_js_error(&ctx, e))?;
        host.set("setStatus", status_fn)
            .map_err(|e| describe_js_error(&ctx, e))?;

        let note_shared = shared.clone();
        let note_fn = Function::new(ctx.clone(), move |note: String| {
            if let Ok(mut s) = note_shared.lock() {
                s.detail_note = if note.trim().is_empty() { None } else { Some(note) };
            }
        })
        .map_err(|e| describe_js_error(&ctx, e))?;
        host.set("setNote", note_fn).map_err(|e| describe_js_error(&ctx, e))?;

        globals
            .set("openmouse", host)
            .map_err(|e| describe_js_error(&ctx, e))?;

        // Provide a minimal module.exports shim so plugins can either assign
        // global hooks or export an object.
        ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
            .map_err(|e| describe_js_error(&ctx, e))?;

        ctx.eval::<(), _>(source.as_str())
            .map_err(|e| describe_js_error(&ctx, e))?;

        // Invoke onEnable(config, state) if defined.
        let bootstrap = format!(
            "(() => {{\n\
               const __p = (module && module.exports && typeof module.exports === 'object' && Object.keys(module.exports).length > 0) ? module.exports : globalThis;\n\
               globalThis.__openmouse_plugin = __p;\n\
               const __cfg = JSON.parse({cfg});\n\
               const __st = JSON.parse({st});\n\
               if (typeof __p.onEnable === 'function') __p.onEnable(__cfg, __st);\n\
             }})();",
            cfg = serde_json::to_string(&initial_config).unwrap_or_else(|_| "\"{}\"".into()),
            st = serde_json::to_string(&initial_state).unwrap_or_else(|_| "\"{}\"".into()),
        );
        ctx.eval::<(), _>(bootstrap.as_str())
            .map_err(|e| describe_js_error(&ctx, e))?;

        if let Ok(mut s) = shared.lock() {
            if matches!(s.status, PluginStatus::Off) {
                s.status = PluginStatus::Running("Running".to_string());
            }
            s.last_error = None;
        }
        Ok(())
    });

    let ok = init_result.is_ok();
    let _ = init_tx.send(init_result);
    if !ok {
        return;
    }

    while let Ok(mut cmd) = rx.recv() {
        // Coalesce bursty state updates so rapid DPI slider drags only invoke JS once.
        if matches!(cmd, JsCmd::StateChanged(_)) {
            while let Ok(next) = rx.try_recv() {
                cmd = next;
                if !matches!(cmd, JsCmd::StateChanged(_)) {
                    break;
                }
            }
        }

        match cmd {
            JsCmd::StateChanged(state_json) => {
                let script = format!(
                    "(() => {{\n\
                       const __p = globalThis.__openmouse_plugin;\n\
                       if (__p && typeof __p.onStateChange === 'function') {{\n\
                         __p.onStateChange(JSON.parse({st}));\n\
                       }}\n\
                     }})();",
                    st = serde_json::to_string(&state_json).unwrap_or_else(|_| "\"{}\"".into()),
                );
                let err = context.with(|ctx| {
                    ctx.eval::<(), _>(script.as_str())
                        .map_err(|e| describe_js_error(&ctx, e))
                });
                if let Err(msg) = err {
                    if let Ok(mut s) = shared.lock() {
                        s.last_error = Some(msg);
                    }
                }
            }
            JsCmd::ConfigChanged { config_json, state_json } => {
                let script = format!(
                    "(() => {{\n\
                       const __p = globalThis.__openmouse_plugin;\n\
                       if (__p && typeof __p.onConfigChange === 'function') {{\n\
                         __p.onConfigChange(JSON.parse({cfg}), JSON.parse({st}));\n\
                       }}\n\
                     }})();",
                    cfg = serde_json::to_string(&config_json).unwrap_or_else(|_| "\"{}\"".into()),
                    st = serde_json::to_string(&state_json).unwrap_or_else(|_| "\"{}\"".into()),
                );
                let err = context.with(|ctx| {
                    ctx.eval::<(), _>(script.as_str())
                        .map_err(|e| describe_js_error(&ctx, e))
                });
                if let Err(msg) = err {
                    if let Ok(mut s) = shared.lock() {
                        s.last_error = Some(msg);
                    }
                }
            }
            JsCmd::Disable => {
                let _ = context.with(|ctx| {
                    let _ = ctx.eval::<(), _>(
                        "(() => { const __p = globalThis.__openmouse_plugin; if (__p && typeof __p.onDisable === 'function') __p.onDisable(); })();",
                    );
                });
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::manifest::DeviceSnapshot;

    #[test]
    fn js_plugin_runs_lifecycle_and_respects_permissions() {
        let manifest = PluginManifest {
            id: "test-logger".into(),
            name: "Test Logger".into(),
            author: "Tester".into(),
            version: "1.0.0".into(),
            description: "Test".into(),
            verified: false,
            builtin: false,
            icon: "plug".into(),
            permissions: vec![PluginPermission::DeviceRead],
            settings: vec![],
            entry: Some("main.js".into()),
            homepage: None,
        };
        let source = r#"
            module.exports = {
                onEnable(cfg, state) {
                    const count = (state.devices || []).length;
                    const game = state.runningGame;
                    openmouse.setStatus("running", "Active");
                    openmouse.setNote(`devices=${count},game=${game}`);
                },
                onStateChange(state) {
                    const name = state.devices[0] ? state.devices[0].name : "none";
                    openmouse.setNote(`mouse=${name}`);
                }
            };
        "#;
        let mut plugin = JsPlugin::new(manifest, PathBuf::from("."), source.to_string());
        let snapshot = AppSnapshot {
            devices: vec![DeviceSnapshot {
                key: "m1".into(),
                name: "Superlight 2".into(),
                brand: "Logitech".into(),
                keyboard: false,
                dpi: Some(800.0),
                polling_hz: Some(1000.0),
                battery: Some(90.0),
                charging: false,
                connection: Some("Wireless".into()),
                art_path: None,
            }],
            running_game: Some("Counter-Strike 2".into()),
            ..Default::default()
        };
        plugin.enable(&PluginConfig::default(), &snapshot).expect("enable js plugin");
        assert_eq!(plugin.status(), PluginStatus::Running("Active".into()));
        // GameRead was NOT granted, so runningGame must be null.
        assert_eq!(plugin.detail_note().as_deref(), Some("devices=1,game=null"));
        plugin.disable();
        assert_eq!(plugin.status(), PluginStatus::Off);
    }
}
