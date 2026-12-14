//! Timing Attack Lab — local server, in-memory state, no real security. See AGENTS.md.

mod attack;
mod compare;
mod protocol;

use std::io::{self, Write};
use std::sync::Arc;

use attack::run as run_engine;
use attack::Config;
use protocol::{ControlMsg, ServerMsg};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::header;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use compare::Mode;
use futures_util::SinkExt;
use futures_util::StreamExt;
use tokio::sync::mpsc;

#[derive(Clone)]
struct AppState {
    config: Arc<Config>,
}

#[derive(Debug)]
struct Args {
    length: Option<usize>,
    charset: String,
    average_n: usize,
    port: u16,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            length: None,
            charset: "abcdefghijklmnopqrstuvwxyz0123456789".into(),
            average_n: 100,
            port: 3000,
        }
    }
}

fn usage() {
    println!(
        "Timing Attack Lab\n\
         Usage: cargo run -- [OPTIONS]\n\n\
         The secret is requested interactively with echo disabled.\n\n\
         Options:\n\
           --length N      characters to reconstruct (default: secret byte length)\n\
           --charset S     candidate characters (default: a-z and 0-9)\n\
           --average-n N   comparisons per candidate (default: 100)\n\
           --port N        local port (default: 3000)\n\
           --help          show this message\n"
    );
}

fn parse_args() -> Args {
    let mut args = Args::default();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;

    while i < raw.len() {
        let (key, inline) = match raw[i].split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (raw[i].clone(), None),
        };
        let value = match inline {
            Some(v) => v,
            None => {
                i += 1;
                match raw.get(i) {
                    Some(v) => v.clone(),
                    None => {
                        eprintln!("missing value for {key}");
                        std::process::exit(2);
                    }
                }
            }
        };

        match key.as_str() {
            "--length" => match value.parse() {
                Ok(v) => args.length = Some(v),
                Err(_) => {
                    eprintln!("--length must be an integer");
                    std::process::exit(2);
                }
            },
            "--charset" => args.charset = value,
            "--average-n" => match value.parse() {
                Ok(v) => args.average_n = v,
                Err(_) => {
                    eprintln!("--average-n must be an integer");
                    std::process::exit(2);
                }
            },
            "--port" => match value.parse() {
                Ok(v) => args.port = v,
                Err(_) => {
                    eprintln!("--port must be an integer");
                    std::process::exit(2);
                }
            },
            "--help" | "-h" => {
                usage();
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown option: {other} (try --help)");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    args
}

/// Ask a student for the password without echoing it. Nothing goes into argv, shell history
/// or `ps` — the demo should not model the bad habit it is teaching about.
fn ask_secret(charset: &[u8], forced_length: Option<usize>) -> (String, &'static str) {
    loop {
        print!("Secret for this run [a-z, 0-9]  (Enter = labrat42): ");
        let _ = io::stdout().flush();

        let entered = match rpassword::read_password() {
            Ok(line) => line,
            Err(_) => {
                // No TTY (e.g. piped stdin / automated launch): read a plain line.
                let mut line = String::new();
                let _ = io::stdin().read_line(&mut line);
                line
            }
        };
        let trimmed = entered.trim();
        let (secret, source) = if trimmed.is_empty() {
            ("labrat42".to_string(), "default")
        } else {
            (trimmed.to_string(), "prompt")
        };

        if !secret.bytes().all(|b| charset.contains(&b)) {
            println!("  Use only characters from the charset. Try again.");
            continue;
        }
        if let Some(n) = forced_length {
            if n != secret.len() {
                println!("  --length is {n} but that secret is {} bytes. Try again.", secret.len());
                continue;
            }
        }
        return (secret, source);
    }
}

fn main() {
    let args = parse_args();

    if args.charset.is_empty() {
        eprintln!("the charset must not be empty");
        std::process::exit(2);
    }
    if !(1..=10_000).contains(&args.average_n) {
        eprintln!("--average-n must be between 1 and 10000");
        std::process::exit(2);
    }
    if let Some(n) = args.length {
        if n < 1 {
            eprintln!("--length must be at least 1");
            std::process::exit(2);
        }
    }

    let (secret, source) = ask_secret(args.charset.as_bytes(), args.length);
    println!(
        "SECRET LOADED — {} bytes — held in server memory; browser sees it only after solve.",
        secret.len()
    );

    let secret_length = secret.len();
    let config = Config {
        secret: secret.into_bytes(),
        length: args.length.unwrap_or(secret_length),
        charset: args.charset.into_bytes(),
        average_n: args.average_n,
        mode: Mode::Naive, // vulnerable mode is ON by default, as specified
        speed: 20.0,
        secret_source: source.to_string(),
    };
    if let Err(e) = config.validate() {
        eprintln!("configuration error: {e}");
        std::process::exit(2);
    }

    let state = AppState {
        config: Arc::new(config),
    };
    let app = Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
        .route("/app.js", get(script))
        .route("/style.css", get(stylesheet))
        .route("/favicon.ico", get(|| async { axum::http::StatusCode::NO_CONTENT }))
        .route("/ws", get(ws_handler))
        .with_state(state);

    let runtime = tokio::runtime::Runtime::new().expect("failed to start tokio");
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", args.port))
            .await
            .expect("could not bind local port");
        println!("Timing Attack Lab → http://127.0.0.1:{}", args.port);
        axum::serve(listener, app).await.expect("server failed");
    });
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}

async fn script() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/app.js"))
}

async fn stylesheet() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], include_str!("../static/style.css"))
}

async fn ws_handler(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| handle_socket(socket, (*state.config).clone()))
}

async fn handle_socket(socket: WebSocket, config: Config) {
    let (mut sink, mut stream) = socket.split();
    let (control_tx, control_rx) = mpsc::channel::<ControlMsg>(32);
    let (event_tx, mut event_rx) = mpsc::channel::<ServerMsg>(512);

    // The config arrives first and never contains the plaintext secret.
    if event_tx.send(config.to_msg()).await.is_err() {
        return;
    }

    tokio::spawn(run_engine(config, control_rx, event_tx));

    // One task owns the outgoing half of the socket so the engine can stream freely.
    let writer = tokio::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            match serde_json::to_string(&event) {
                Ok(text) => {
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Err(e) => eprintln!("serialization error: {e}"),
            }
        }
    });

    while let Some(Ok(message)) = stream.next().await {
        match message {
            Message::Text(text) => {
                if let Ok(control) = serde_json::from_str::<ControlMsg>(&text) {
                    if control_tx.send(control).await.is_err() {
                        break;
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    drop(control_tx);
    let _ = writer.await;
}
