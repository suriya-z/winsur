//! JS bindings for `electron/hooks.cjs`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use napi_derive::napi;

pub mod js;
pub mod port;
pub mod wire;

#[allow(unused_imports)]
use serde_json::Value;
pub mod utf16;

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[allow(dead_code)]
fn run<T>(f: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

/// `installAllHooks`.
#[napi(js_name = "installAllHooks")]
pub fn install_all_hooks() -> napi::Result<String> {
    run(move || {
        let out = port::install_all_hooks()?;
        crate::js::to_json(&out)
    })
}

/// `uninstallAllHooks`.
#[napi(js_name = "uninstallAllHooks")]
pub fn uninstall_all_hooks() -> napi::Result<String> {
    run(move || {
        let out = port::uninstall_all_hooks()?;
        crate::js::to_json(&out)
    })
}

/// `checkHooksStatus`.
#[napi(js_name = "checkHooksStatus")]
pub fn check_hooks_status() -> napi::Result<String> {
    run(move || {
        let out = port::check_hooks_status()?;
        crate::js::to_json(&out)
    })
}

/// `getHookScriptPath`.
#[napi(js_name = "getHookScriptPath")]
pub fn get_hook_script_path() -> napi::Result<String> {
    run(move || {
        let out = port::get_hook_script_path()?;
        crate::js::to_json(&out)
    })
}

/// `getAgentHosts`.
#[napi(js_name = "getAgentHosts")]
pub fn get_agent_hosts() -> napi::Result<String> {
    run(move || {
        let out = port::get_agent_hosts()?;
        crate::js::to_json(&out)
    })
}

/// `buildHttpHooks`.
#[napi(js_name = "buildHttpHooks")]
pub fn build_http_hooks(gate: bool) -> napi::Result<String> {
    run(move || {
        let out = port::build_http_hooks(gate)?;
        crate::js::to_json(&out)
    })
}

/// `stripWinsurHooks`.
#[napi(js_name = "stripWinsurHooks")]
pub fn strip_winsur_hooks(groups: String) -> napi::Result<String> {
    run(move || {
        let groups = crate::js::from_json(&groups)?;
        let out = port::strip_winsur_hooks(groups)?;
        crate::js::to_json(&out)
    })
}

/// `hookCommand`.
#[napi(js_name = "hookCommand")]
pub fn hook_command(
    script_path: String,
    event_name: String,
    host_type_id: String,
) -> napi::Result<String> {
    run(move || {
        let script_path = crate::js::from_json(&script_path)?;
        let event_name = crate::js::from_json(&event_name)?;
        let host_type_id = crate::js::from_json(&host_type_id)?;
        let out = port::hook_command(script_path, event_name, host_type_id)?;
        crate::js::to_json(&out)
    })
}

// ---- the binary wire ------------------------------------------------------------------------

type WireBuffers = (
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint32Array,
);

thread_local! {
    static WIRE: std::cell::RefCell<Option<WireBuffers>> = const { std::cell::RefCell::new(None) };
    static PENDING: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers the argument, result and argument-length buffers `index.cjs` uses.
#[napi(js_name = "rustAnythingWireInit")]
pub fn rust_anything_wire_init(
    input: napi::bindgen_prelude::Uint8Array,
    output: napi::bindgen_prelude::Uint8Array,
    mut len: napi::bindgen_prelude::Uint32Array,
) {
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        if let Some((_, _, old)) = w.as_mut() {
            // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
            let old = unsafe { old.as_mut() };
            if let Some(owner) = old.get_mut(1) {
                *owner = 0;
            }
        }
        // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
        if let Some(owner) = unsafe { len.as_mut() }.get_mut(1) {
            *owner = 1;
        }
        *w = Some((input, output, len));
    });
}

/// Copies a result that did not fit into the (now larger) result buffer.
#[napi(js_name = "rustAnythingWireFlush")]
pub fn rust_anything_wire_flush() -> f64 {
    let bytes = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let Some((_, output, _)) = w.as_mut() else {
            return -1.0;
        };
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n as f64
    })
}

/// Reads the argument bytes (`wLen[0]` of them), runs `f`, and writes its result; a negative
/// return is the size of a result that did not fit, kept for `rustAnythingWireFlush`.
fn wire_io(
    f: impl FnOnce(&mut wire::Reader, &mut wire::Writer) -> Result<(), String>,
) -> napi::Result<f64> {
    WIRE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some((input, output, len)) = guard.as_mut() else {
            return Err(napi::Error::from_reason(
                "rust-anything: the wire buffers are not registered",
            ));
        };
        let len = (len.first().copied().unwrap_or(0) as usize).min(input.len());
        let mut w = wire::Writer(SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut())));
        w.0.clear();
        let result = run(|| f(&mut wire::Reader::new(&input[..len]), &mut w));
        let keep = |w: wire::Writer| SCRATCH.with(|s| *s.borrow_mut() = w.0);
        match result {
            // A result of another shape than the TS type: JS runs the call through JSON.
            Err(e) if e.reason.starts_with(wire::MISMATCH) => {
                keep(w);
                return Ok(f64::NAN);
            }
            Err(e) => {
                keep(w);
                let mut m = wire::Writer::default();
                m.string16(&e.reason);
                // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
                let out = unsafe { output.as_mut() };
                if m.0.len() > out.len() {
                    return Err(e);
                }
                out[..m.0.len()].copy_from_slice(&m.0);
                return Ok(f64::INFINITY);
            }
            Ok(()) => {}
        }
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = w.0.len();
        if n > out.len() {
            PENDING.with(|p| *p.borrow_mut() = w.0);
            return Ok(-(n as f64));
        }
        out[..n].copy_from_slice(&w.0);
        keep(w);
        Ok(n as f64)
    })
}

static S_INSTALL_ALL_HOOKS_OUT: wire::Schema = wire::Schema::Dyn;

/// `installAllHooks` over the binary wire.
#[napi(js_name = "installAllHooksWire")]
pub fn install_all_hooks_wire() -> napi::Result<f64> {
    wire_io(|_r, w| {
        let out = &port::install_all_hooks()?;
        wire::write_value(w, out, &S_INSTALL_ALL_HOOKS_OUT)?;
        Ok(())
    })
}

static S_UNINSTALL_ALL_HOOKS_OUT: wire::Schema = wire::Schema::Dyn;

/// `uninstallAllHooks` over the binary wire.
#[napi(js_name = "uninstallAllHooksWire")]
pub fn uninstall_all_hooks_wire() -> napi::Result<f64> {
    wire_io(|_r, w| {
        let out = &port::uninstall_all_hooks()?;
        wire::write_value(w, out, &S_UNINSTALL_ALL_HOOKS_OUT)?;
        Ok(())
    })
}

static S_CHECK_HOOKS_STATUS_OUT: wire::Schema = wire::Schema::Dyn;

/// `checkHooksStatus` over the binary wire.
#[napi(js_name = "checkHooksStatusWire")]
pub fn check_hooks_status_wire() -> napi::Result<f64> {
    wire_io(|_r, w| {
        let out = &port::check_hooks_status()?;
        wire::write_value(w, out, &S_CHECK_HOOKS_STATUS_OUT)?;
        Ok(())
    })
}

static S_GET_HOOK_SCRIPT_PATH_OUT: wire::Schema = wire::Schema::Dyn;

/// `getHookScriptPath` over the binary wire.
#[napi(js_name = "getHookScriptPathWire")]
pub fn get_hook_script_path_wire() -> napi::Result<f64> {
    wire_io(|_r, w| {
        let out = &port::get_hook_script_path()?;
        wire::write_value(w, out, &S_GET_HOOK_SCRIPT_PATH_OUT)?;
        Ok(())
    })
}

static S_GET_AGENT_HOSTS_OUT: wire::Schema = wire::Schema::Dyn;

/// `getAgentHosts` over the binary wire.
#[napi(js_name = "getAgentHostsWire")]
pub fn get_agent_hosts_wire() -> napi::Result<f64> {
    wire_io(|_r, w| {
        let out = &port::get_agent_hosts()?;
        wire::write_value(w, out, &S_GET_AGENT_HOSTS_OUT)?;
        Ok(())
    })
}

static S_BUILD_HTTP_HOOKS_OUT: wire::Schema = wire::Schema::Dyn;

/// `buildHttpHooks` over the binary wire.
#[napi(js_name = "buildHttpHooksWire")]
pub fn build_http_hooks_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let gate: bool = r.bool()?;
        let out = &port::build_http_hooks(gate)?;
        wire::write_value(w, out, &S_BUILD_HTTP_HOOKS_OUT)?;
        Ok(())
    })
}

static S_STRIP_WINSUR_HOOKS_0: wire::Schema = wire::Schema::Dyn;
static S_STRIP_WINSUR_HOOKS_OUT: wire::Schema = wire::Schema::Dyn;

/// `stripWinsurHooks` over the binary wire.
#[napi(js_name = "stripWinsurHooksWire")]
pub fn strip_winsur_hooks_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let groups: serde_json::Value = wire::read_value(r, &S_STRIP_WINSUR_HOOKS_0)?;
        let out = &port::strip_winsur_hooks(groups)?;
        wire::write_value(w, out, &S_STRIP_WINSUR_HOOKS_OUT)?;
        Ok(())
    })
}

static S_HOOK_COMMAND_0: wire::Schema = wire::Schema::Dyn;
static S_HOOK_COMMAND_1: wire::Schema = wire::Schema::Dyn;
static S_HOOK_COMMAND_2: wire::Schema = wire::Schema::Dyn;
static S_HOOK_COMMAND_OUT: wire::Schema = wire::Schema::Dyn;

/// `hookCommand` over the binary wire.
#[napi(js_name = "hookCommandWire")]
pub fn hook_command_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let script_path: serde_json::Value = wire::read_value(r, &S_HOOK_COMMAND_0)?;
        let event_name: serde_json::Value = wire::read_value(r, &S_HOOK_COMMAND_1)?;
        let host_type_id: serde_json::Value = wire::read_value(r, &S_HOOK_COMMAND_2)?;
        let out = &port::hook_command(script_path, event_name, host_type_id)?;
        wire::write_value(w, out, &S_HOOK_COMMAND_OUT)?;
        Ok(())
    })
}
