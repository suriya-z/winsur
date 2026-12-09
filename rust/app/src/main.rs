mod desktop;
mod original;
mod units;

use std::net::SocketAddr;

use axum::serve::ListenerExt;
use original::shutdown_signal;

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("hook") => {
            let event = args.next().unwrap_or_default();
            let host = args.next().unwrap_or_default();
            std::process::exit(win_ops::hook::run_hook_cli(&event, &host));
        }
        Some("win") => {
            let code = run_win_cli(args);
            std::process::exit(code);
        }
        Some("run") => {
            let rest: Vec<String> = args.collect();
            let cmd = rest.join(" ");
            if cmd.trim().is_empty() {
                eprintln!("usage: winsur run <command...>");
                std::process::exit(2);
            }
            match win_ops::conpty::run_interactive(&cmd) {
                Ok(code) => std::process::exit(code as i32),
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            }
        }
        Some("serve") => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            rt.block_on(run_standalone_server());
        }
        // No arguments is what a double-click on winsur.exe sends: open the notch.
        None | Some("ui") | Some("gui") | Some("desktop") => {
            let expanded = args.any(|a| a == "--expanded");
            std::process::exit(desktop::launch_desktop_ui(expanded));
        }
        // The rust-anything front door (`app replay --build "winsur.exe replay"`). It needs Node
        // and the repository, so it is never the default.
        Some("replay") => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            rt.block_on(run_replay_server());
        }
        Some(other) => {
            eprintln!(
                "winsur: unknown command `{other}`\n\
                 usage: winsur [ui [--expanded] | serve | hook <event> [host] | win <pick|focus|send> ... | run <cmd...> | replay]"
            );
            std::process::exit(2);
        }
    }
}

fn run_win_cli(mut args: impl Iterator<Item = String>) -> i32 {
    match args.next().as_deref() {
        Some("pick") => {
            let cwd = args.next().unwrap_or_default();
            let name = args.next().unwrap_or_default();
            let agent_type = args.next().unwrap_or_default();
            let allow_any = args.next().is_some_and(|v| v == "1" || v == "true");
            let (best, wins, agent_pid) =
                win_ops::win32::pick_terminal_window(&cwd, &name, &agent_type, allow_any);
            let out = serde_json::json!({
                "matched": best.is_some(),
                "wins": wins,
                "agentPid": agent_pid,
                "best": best.map(|w| serde_json::json!({
                    "hwnd": w.hwnd,
                    "pid": w.pid,
                    "title": w.title,
                    "className": w.class_name,
                    "procName": w.proc_name,
                    "score": w.score,
                })),
            });
            println!("{out}");
            0
        }
        Some("focus") => {
            let cwd = args.next().unwrap_or_default();
            let name = args.next().unwrap_or_default();
            let agent_type = args.next().unwrap_or_default();
            match win_ops::win32::focus_terminal(&cwd, &name, &agent_type) {
                Ok(detail) => {
                    println!("{detail}");
                    0
                }
                Err(err) => {
                    eprintln!("{err}");
                    1
                }
            }
        }
        Some("send") => {
            let cwd = args.next().unwrap_or_default();
            let name = args.next().unwrap_or_default();
            let agent_type = args.next().unwrap_or_default();
            let msg: String = args.collect::<Vec<_>>().join(" ");
            match win_ops::win32::send_text_to_window(&cwd, &name, &agent_type, &msg) {
                Ok(detail) => {
                    println!("{detail}");
                    0
                }
                Err(err) => {
                    eprintln!("{err}");
                    1
                }
            }
        }
        _ => {
            eprintln!("usage: winsur win <pick|focus|send> [cwd] [name] [agent_type] ...");
            2
        }
    }
}

async fn run_standalone_server() {
    let app = units::agent::standalone_service();
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(18900);
    let listener = tokio::net::TcpListener::bind(listen_addr(port))
        .await
        .expect("binding the standalone port");
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("serving standalone");
}

/// Every server mode listens on this PC only. The hook server holds permission decisions and
/// its Host check stops browsers, not other machines, so it must never face the network.
fn listen_addr(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

async fn run_replay_server() {
    original::report_fallbacks();
    let original = original::Original::start().await;
    let app = units::router().with_state(original.clone());
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(18900);
    let listener = tokio::net::TcpListener::bind(listen_addr(port))
        .await
        .expect("binding the port");
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    let serving = axum::serve(listener, app).with_graceful_shutdown(shutdown_signal());
    tokio::select! {
        served = std::future::IntoFuture::into_future(serving) => served.expect("serving"),
        () = async {
            shutdown_signal().await;
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        } => {}
    }
    original.stop();
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_server_mode_listens_on_this_pc_only() {
        assert!(super::listen_addr(18900).ip().is_loopback());
    }
}
