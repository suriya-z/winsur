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
        Some("ui") | Some("gui") | Some("desktop") => {
            let expanded = args.any(|a| a == "--expanded");
            std::process::exit(desktop::launch_desktop_ui(expanded));
        }
        _ => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            rt.block_on(run_replay_server());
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
    let app = units::agent::standalone_router();
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(18900);
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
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

async fn run_replay_server() {
    original::report_fallbacks();
    let original = original::Original::start().await;
    let app = units::router().with_state(original.clone());
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(18900);
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port)))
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
