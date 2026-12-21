use crate::error::{AppError, Result};
use serde::Deserialize;
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceTextBody {
    pub text: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub speaker: Option<String>,
}

/// Parse a raw HTTP/1.1 request. Used by the hook bridge and unit tests.
pub fn parse_http_request(raw: &str) -> Result<HttpRequest> {
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .unwrap_or((raw, ""));
    let mut lines = head.lines();
    let request_line = lines
        .next()
        .ok_or_else(|| AppError::new("空的 HTTP 请求"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    if method.is_empty() || path.is_empty() {
        return Err(AppError::new("无法解析 HTTP 请求行"));
    }
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    Ok(HttpRequest {
        method,
        path,
        headers,
        body: body.to_string(),
    })
}

pub fn parse_source_text(body: &str) -> Result<SourceTextBody> {
    let parsed: SourceTextBody = serde_json::from_str(body)
        .map_err(|_| AppError::new("JSON 无效，需要 {\"text\":\"...\"}"))?;
    if parsed.text.trim().is_empty() {
        return Err(AppError::new("文本为空"));
    }
    Ok(parsed)
}

pub fn header_value<'a>(req: &'a HttpRequest, name: &str) -> Option<&'a str> {
    req.headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn read_request(stream: &mut TcpStream) -> Result<HttpRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_header_end(&buf) {
            let header_text = String::from_utf8_lossy(&buf[..pos]).to_string();
            let mut req = parse_http_request(&format!("{header_text}\r\n\r\n"))?;
            let content_length = header_value(&req, "content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let mut body = buf[pos..].to_vec();
            while body.len() < content_length {
                let n = stream.read(&mut tmp)?;
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&tmp[..n]);
            }
            if body.len() > content_length {
                body.truncate(content_length);
            }
            req.body = String::from_utf8_lossy(&body).to_string();
            return Ok(req);
        }
        if buf.len() > 1_000_000 {
            return Err(AppError::new("请求过大"));
        }
    }
    let text = String::from_utf8_lossy(&buf);
    parse_http_request(&text)
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
        .or_else(|| buf.windows(2).position(|w| w == b"\n\n").map(|i| i + 2))
}

fn write_response(stream: &mut TcpStream, status: u16, reason: &str, body: &str) {
    let payload = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(payload.as_bytes());
}

pub type HookHandler = Arc<dyn Fn(SourceTextBody) -> serde_json::Value + Send + Sync>;

pub struct HookServer {
    stop: Arc<AtomicBool>,
}

impl HookServer {
    pub fn start(host: &str, port: u16, handler: HookHandler) -> Result<Self> {
        let listener = TcpListener::bind((host, port))
            .map_err(|e| AppError::new(format!("无法监听 Hook 端口 {host}:{port}：{e}")))?;
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        thread::Builder::new()
            .name("gt-hook".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let handler = handler.clone();
                            thread::spawn(move || handle_client(&mut stream, handler));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(40));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(80)),
                    }
                }
            })
            .map_err(|e| AppError::new(format!("无法启动 Hook 线程：{e}")))?;
        Ok(Self { stop })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn handle_client(stream: &mut TcpStream, handler: HookHandler) {
    let request = match read_request(stream) {
        Ok(req) => req,
        Err(err) => {
            write_response(
                stream,
                400,
                "Bad Request",
                &json!({"error": err.message}).to_string(),
            );
            return;
        }
    };

    if request.method == "OPTIONS" {
        write_response(stream, 204, "No Content", "");
        return;
    }

    if request.method == "GET" && (request.path == "/api/health" || request.path == "/health") {
        write_response(stream, 200, "OK", &json!({"ok": true}).to_string());
        return;
    }

    if request.method == "POST" && request.path == "/api/source/text" {
        match parse_source_text(&request.body) {
            Ok(body) => {
                let result = handler(body);
                write_response(stream, 200, "OK", &result.to_string());
            }
            Err(err) => write_response(
                stream,
                400,
                "Bad Request",
                &json!({"error": err.message}).to_string(),
            ),
        }
        return;
    }

    write_response(
        stream,
        404,
        "Not Found",
        &json!({"error": "未找到接口"}).to_string(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_post_source_text() {
        let raw = "POST /api/source/text HTTP/1.1\r\nHost: 127.0.0.1:8790\r\nContent-Type: application/json\r\nContent-Length: 18\r\n\r\n{\"text\":\"こんにちは\"}";
        let req = parse_http_request(raw).unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/api/source/text");
        let body = parse_source_text(&req.body).unwrap();
        assert_eq!(body.text, "こんにちは");
    }

    #[test]
    fn rejects_empty_text() {
        assert!(parse_source_text("{\"text\":\"\"}").is_err());
        assert!(parse_source_text("{}").is_err());
    }
}
