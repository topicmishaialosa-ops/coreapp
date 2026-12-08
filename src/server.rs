use crate::bootsearch;
use crate::engine::{BootSearchState, Engine, Line};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");

pub fn serve(engine: Engine) {
    let addr = std::env::var("COREAPP_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("не удалось занять {addr}: {e}");
            std::process::exit(1);
        }
    };

    println!("CoreApp // C+Rust");
    println!("GUI:  http://{addr}/");
    println!("API:  GET /api/state | POST /api/exec | GET /api/export");
    println!("      GET /api/boot-search?model=<модель>&mode=precise|general");
    println!("Ctrl+C для остановки.");

    let shared = Arc::new(Mutex::new(engine));
    {
        let tick_state = Arc::clone(&shared);
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(700));
            if let Ok(mut engine) = tick_state.lock() {
                if engine.is_watching() {
                    engine.tick();
                }
                if engine.capture_pending() {
                    engine.capture();
                }
            }
        });
    }
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&shared);
                std::thread::spawn(move || {
                    let _ = handle(stream, state);
                });
            }
            Err(e) => eprintln!("accept: {e}"),
        }
    }
}

fn handle(mut stream: TcpStream, engine: Arc<Mutex<Engine>>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return respond(&mut stream, 400, "text/plain; charset=utf-8", "bad request");
    }
    let method = parts[0];
    let target = parts[1];
    let (path, query) = target.split_once('?').unwrap_or((target, ""));

    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some(value) = trimmed.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    content_length = content_length.min(64 * 1024);

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => {
            respond(&mut stream, 200, "text/html; charset=utf-8", INDEX_HTML)
        }
        ("GET", "/app.js") => respond(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            APP_JS,
        ),
        ("GET", "/api/boot-search") => {
            let model = query_param(query, "model")
                .or_else(|| query_param(query, "q"))
                .unwrap_or_default();
            if model.trim().is_empty() {
                respond(
                    &mut stream,
                    400,
                    "application/json; charset=utf-8",
                    "{\"error\":\"model is required\"}",
                )
            } else if model.chars().count() > 120 {
                respond(
                    &mut stream,
                    400,
                    "application/json; charset=utf-8",
                    "{\"error\":\"model is too long\"}",
                )
            } else {
                let mode = match query_param(query, "mode").as_deref() {
                    None | Some("") => bootsearch::SearchMode::Precise,
                    Some(value) => match bootsearch::SearchMode::parse(value) {
                        Some(mode) => mode,
                        None => {
                            return respond(
                                &mut stream,
                                400,
                                "application/json; charset=utf-8",
                                "{\"error\":\"mode must be precise or general\"}",
                            );
                        }
                    },
                };
                match bootsearch::search(&model, mode) {
                    Ok(results) => {
                        let json = boot_search_json(&model, mode, &results);
                        respond(&mut stream, 200, "application/json; charset=utf-8", &json)
                    }
                    Err(e) => {
                        let json = format!("{{\"error\":{}}}", json_str(&e));
                        respond(&mut stream, 502, "application/json; charset=utf-8", &json)
                    }
                }
            }
        }
        ("GET", "/api/state") => {
            let json = {
                let engine = engine.lock().unwrap();
                state_json(&engine)
            };
            respond(&mut stream, 200, "application/json; charset=utf-8", &json)
        }
        ("GET", "/api/export") => {
            let text = {
                let engine = engine.lock().unwrap();
                log_text(&engine)
            };
            respond_with_headers(
                &mut stream,
                200,
                "text/plain; charset=utf-8",
                &[(
                    "Content-Disposition",
                    "attachment; filename=\"coreapp-log.txt\"",
                )],
                &text,
            )
        }
        ("POST", "/api/exec") => {
            let command = String::from_utf8_lossy(&body).trim().to_string();
            let json = {
                let mut engine = engine.lock().unwrap();
                if !command.is_empty() {
                    engine.exec(&command);
                }
                state_json(&engine)
            };
            respond(&mut stream, 200, "application/json; charset=utf-8", &json)
        }
        ("OPTIONS", _) => respond_with_headers(
            &mut stream,
            204,
            "text/plain; charset=utf-8",
            &[("Allow", "GET, POST, OPTIONS")],
            "",
        ),
        _ => respond(&mut stream, 404, "text/plain; charset=utf-8", "not found"),
    }
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    respond_with_headers(stream, status, content_type, &[], body)
}

fn respond_with_headers(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        502 => "Bad Gateway",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.as_bytes().len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn query_param(raw: &str, name: &str) -> Option<String> {
    for pair in raw.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == name {
            let value = value.replace('+', " ");
            return Some(bootsearch::percent_decode(&value));
        }
    }
    None
}

fn boot_results_json(results: &[bootsearch::BootResult]) -> String {
    let mut s = String::with_capacity(2048);
    s.push('[');
    for (i, result) in results.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"title\":{},\"url\":{},\"snippet\":{},\"direct\":{},\"download\":{}}}",
            json_str(&result.title),
            json_str(&result.url),
            json_str(&result.snippet),
            result.direct,
            result.download
        ));
    }
    s.push(']');
    s
}

fn boot_search_json(
    query: &str,
    mode: bootsearch::SearchMode,
    results: &[bootsearch::BootResult],
) -> String {
    format!(
        "{{\"query\":{},\"mode\":{},\"results\":{}}}",
        json_str(query),
        json_str(mode.label()),
        boot_results_json(results)
    )
}

fn boot_search_state_json(state: &BootSearchState) -> String {
    format!(
        "{{\"id\":{},\"query\":{},\"mode\":{},\"results\":{}}}",
        state.id,
        json_str(&state.query),
        json_str(&state.mode),
        boot_results_json(&state.results)
    )
}

fn state_json(engine: &Engine) -> String {
    let backend = engine
        .backend
        .as_ref()
        .map(|b| b.label.as_str())
        .unwrap_or("");

    let mut s = String::with_capacity(4096);
    s.push('{');
    s.push_str(&format!("\"started\":{},", engine.started));
    s.push_str(&format!("\"watching\":{},", engine.watching));
    s.push_str(&format!("\"c_ready\":{},", engine.c_ready));
    s.push_str(&format!("\"ops\":{},", engine.ops));
    s.push_str(&format!("\"backend\":{},", json_str(backend)));
    s.push_str(&format!("\"payload\":{},", json_str(&engine.payload)));
    s.push_str(&format!("\"usb\":{},", json_str(&engine.usb)));
    s.push_str(&format!("\"serial\":{},", json_str(&engine.serial)));
    s.push_str("\"boot_search\":");
    match &engine.boot_search {
        Some(state) => s.push_str(&boot_search_state_json(state)),
        None => s.push_str("null"),
    }
    s.push(',');
    s.push_str("\"log\":[");
    for (i, line) in engine.log.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&line_json(line));
    }
    s.push_str("]}");
    s
}

fn line_json(line: &Line) -> String {
    format!(
        "{{\"tag\":{},\"text\":{}}}",
        json_str(&line.tag),
        json_str(&line.text)
    )
}

fn log_text(engine: &Engine) -> String {
    let mut s = String::new();
    for line in &engine.log {
        s.push_str(&format!("[{}] {}\n", line.tag, line.text));
    }
    s
}

fn json_str(input: &str) -> String {
    let mut s = String::with_capacity(input.len() + 2);
    s.push('"');
    for c in input.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 => s.push_str(&format!("\\u{:04x}", c as u32)),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}
